use gpui::{
    App, BoxShadow, ClickEvent, Div, ElementId, Pixels, Rgba, Stateful, Window, WindowAppearance,
    div, prelude::*, px, rgb, svg,
};

#[derive(Clone, Copy)]
pub struct Theme {
    pub background: Rgba,
    pub text: Rgba,
    pub field: Rgba,
    pub button: Rgba,
    pub muted: Rgba,
    pub error: Rgba,
    pub border: Rgba,
    pub focus: Rgba,
}

impl Theme {
    pub fn from_window(window: &Window) -> Self {
        match window.appearance() {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self {
                background: rgb(0xf6f6f6),
                text: rgb(0x0f0f0f),
                field: rgb(0xffffff),
                button: rgb(0xffffff),
                muted: rgb(0x595959),
                error: rgb(0xa52925),
                border: rgb(0xd0d0d0),
                focus: rgb(0x646cff),
            },
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self {
                background: rgb(0x2f2f2f),
                text: rgb(0xf6f6f6),
                field: rgb(0x1c1c1c),
                button: rgb(0x1c1c1c),
                muted: rgb(0xbcbcbc),
                error: rgb(0xff9a94),
                border: rgb(0x555555),
                focus: rgb(0x949aff),
            },
        }
    }

    pub fn button(
        self,
        label: &'static str,
        enabled: bool,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        clickable(
            div().id(label).px(px(8.)).py(px(4.)).child(label),
            enabled,
            listener,
        )
        .rounded(px(4.))
        .text_size(px(12.))
        .line_height(px(16.))
        .bg(self.button)
        .shadow(control_shadow())
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Play,
    Pause,
    Statistics,
    Settings,
    Kimai,
}

impl Icon {
    pub fn render(self, size: Pixels, color: Rgba) -> impl IntoElement {
        let data = match self {
            Self::Play => include_bytes!("../../icons/controls/play.svg").as_slice(),
            Self::Pause => include_bytes!("../../icons/controls/pause.svg").as_slice(),
            Self::Statistics => include_bytes!("../../icons/controls/statistics.svg").as_slice(),
            Self::Settings => include_bytes!("../../icons/controls/settings.svg").as_slice(),
            Self::Kimai => include_bytes!("../../icons/controls/kimai.svg").as_slice(),
        };
        let width = match self {
            Self::Kimai => size * 0.75,
            _ => size,
        };
        svg()
            .w(width)
            .h(size)
            .flex_shrink_0()
            .data(data)
            .text_color(color)
    }

    pub fn footer_button(
        self,
        id: impl Into<ElementId>,
        label: &'static str,
        enabled: bool,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        clickable(
            div()
                .id(id)
                .aria_label(label)
                .size(px(34.))
                .child(self.render(px(24.), rgb(0x808080))),
            enabled,
            listener,
        )
    }
}

pub fn clickable(
    element: Stateful<Div>,
    enabled: bool,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let element = element
        .role(gpui::Role::Button)
        .flex()
        .justify_center()
        .items_center();
    if enabled {
        element
            .tab_index(0)
            .focus_visible(|style| style.border_1().border_color(rgb(0x646cff)))
            .cursor_pointer()
            .hover(|style| style.opacity(0.8))
            .on_click(listener)
    } else {
        element.opacity(0.55)
    }
}

pub fn control_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(2.), gpui::black().opacity(0.2)).blur_radius(px(2.))]
}
