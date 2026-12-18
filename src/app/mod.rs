mod booking;
mod settings_page;
mod startup;
mod statistics_page;
mod timer;
mod updates;
#[cfg(target_os = "linux")]
mod window_frame;

pub(crate) use startup::run;

use chrono::Local;
use gpui::{App, Context, Div, MouseButton, Render, Task, Window, actions, div, prelude::*, px};
use std::time::{Duration, Instant};

use crate::{
    data::{
        config_path, selection,
        settings::{self, Config},
        statistics::Statistics,
        timesheets::{Activity, Connection, Project, Timesheet},
    },
    desktop::{tray::Tray, updater::PreparedUpdate},
    ui::{
        appearance::{Icon, Theme},
        scrollbar::Scrollbar,
    },
};
use booking::OpenDropdown;
use settings_page::SettingsForm;

actions!(kimaier, [Quit, TabNext, TabPrevious]);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Control,
    Settings,
    Statistics,
}

struct KimaierView {
    config: Config,
    page: Page,
    tray: Option<Tray>,
    form: Option<SettingsForm>,
    projects: Vec<Project>,
    activities: Vec<Activity>,
    loaded_connection_key: String,
    selected_project_id: i64,
    selected_activity_id: i64,
    dropdown: Option<OpenDropdown>,
    options_task: Option<Task<()>>,
    options_error: Option<String>,
    running: Option<Vec<Timesheet>>,
    control_task: Option<Task<()>>,
    timer_changing: bool,
    control_error: Option<String>,
    last_status: Option<Instant>,
    statistics: Option<Statistics>,
    statistics_task: Option<Task<()>>,
    statistics_error: Option<String>,
    last_statistics: Option<Instant>,
    history_task: Option<Task<()>>,
    history_message: Option<String>,
    settings_message: Option<String>,
    pending_update: Option<PreparedUpdate>,
    updating: bool,
    scrollbar: Scrollbar,
}

impl KimaierView {
    fn new(cx: &mut Context<Self>) -> Self {
        let (config, settings_message) = config_path()
            .and_then(|path| settings::load(&path))
            .map(|config| (config, None))
            .unwrap_or_else(|error| {
                (
                    Config::default(),
                    Some(format!("Could not load settings: {error}")),
                )
            });
        let user = &config.user;
        let page = if config.is_configured()
            && user.project_id > 0
            && user.activity_id > 0
            && user.week_hours > 0.
            && !user.work_days.is_empty()
            && !user.work_start.is_empty()
        {
            Page::Control
        } else {
            Page::Settings
        };
        let mut view = Self {
            page,
            tray: None,
            form: (page == Page::Settings).then(|| SettingsForm::new(user, cx)),
            selected_project_id: user.project_id,
            selected_activity_id: user.activity_id,
            config,
            projects: Vec::new(),
            activities: Vec::new(),
            loaded_connection_key: String::new(),
            dropdown: None,
            options_task: None,
            options_error: None,
            running: None,
            control_task: None,
            timer_changing: false,
            control_error: None,
            last_status: None,
            statistics: None,
            statistics_task: None,
            statistics_error: None,
            last_statistics: None,
            history_task: None,
            history_message: None,
            settings_message,
            pending_update: None,
            updating: false,
            scrollbar: Scrollbar::default(),
        };
        if view.config.is_configured() {
            view.load_choices(cx);
        }
        view.tick(cx);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            loop {
                executor.timer(Duration::from_secs(1)).await;
                if entity.update(cx, Self::tick).is_err() {
                    break;
                }
            }
        })
        .detach();
        view
    }

    fn connection(&self, cx: &App) -> Connection {
        self.form.as_ref().map_or_else(
            || Connection::from(&self.config.user),
            |form| form.connection(cx),
        )
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.install_update_when_idle(cx);
        if self.updating {
            return;
        }

        let due = |last: Option<Instant>| {
            last.is_none_or(|last| last.elapsed() >= Duration::from_secs(60))
        };
        match self.page {
            Page::Control if self.dropdown.is_none() && due(self.last_status) => {
                self.refresh_timer(cx)
            }
            Page::Statistics
                if due(self.last_statistics)
                    || (self.statistics_error.is_none()
                        && self
                            .statistics
                            .as_ref()
                            .is_some_and(|stats| !stats.is_current_day(Local::now()))) =>
            {
                self.refresh_statistics(cx);
            }
            _ => {}
        }
        if self.page != Page::Settings {
            cx.notify();
        }
    }

    fn go_to(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.updating || self.page == page {
            return;
        }
        self.page = page;
        self.scrollbar = Scrollbar::default();
        self.form = (page == Page::Settings).then(|| SettingsForm::new(&self.config.user, cx));
        self.selected_project_id = self.config.user.project_id;
        self.selected_activity_id = self.config.user.activity_id;
        self.close_dropdown(cx);
        self.options_error = None;
        self.options_task = None;
        self.settings_message = None;
        self.history_message = None;
        let connection = self.connection(cx);
        if self.config.is_configured()
            && (page == Page::Settings
                || self.loaded_connection_key != selection::connection_key(&connection))
        {
            self.load_choices(cx);
        }
        match page {
            Page::Control => self.refresh_timer(cx),
            Page::Statistics => self.refresh_statistics(cx),
            Page::Settings => {}
        }
        cx.notify();
    }

    fn install_tray(&mut self, window: &Window, cx: &mut App) {
        match Tray::new(window, cx, |cx| cx.dispatch_action(&Quit)) {
            Ok(mut tray) => {
                tray.set_running(
                    self.running
                        .as_ref()
                        .is_some_and(|entries| !entries.is_empty()),
                );
                self.tray = Some(tray);
            }
            Err(error) => log::error!("Could not create tray icon: {error}"),
        }
    }

    fn render_footer(&self, cx: &Context<Self>) -> Div {
        let running = self.running.as_ref().is_some_and(|list| !list.is_empty());
        let (icon, label, page) = match self.page {
            Page::Control => (Icon::Statistics, "Statistics", Page::Statistics),
            _ => (
                if running { Icon::Pause } else { Icon::Play },
                "Timer",
                Page::Control,
            ),
        };
        let url = &self.config.user.api_url;
        let has_kimai_url =
            reqwest::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
        div()
            .flex()
            .justify_center()
            .gap(px(12.))
            .py(px(10.))
            .flex_shrink_0()
            .child(icon.footer_button(
                "timer-statistics-toggle",
                label,
                true,
                cx.listener(move |view, _, _, cx| view.go_to(page, cx)),
            ))
            .child(Icon::Settings.footer_button(
                "settings-button",
                "Settings",
                true,
                cx.listener(|view, _, _, cx| view.go_to(Page::Settings, cx)),
            ))
            .child(Icon::Kimai.footer_button(
                "open-kimai",
                "Open Kimai",
                has_kimai_url,
                cx.listener(|view, _, _, cx| cx.open_url(&view.config.user.api_url)),
            ))
    }
}
fn message(theme: Theme, value: &str, error: bool) -> Div {
    div()
        .text_size(px(12.))
        .text_color(if error { theme.error } else { theme.muted })
        .child(value.to_owned())
}

impl Render for KimaierView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::from_window(window);
        if self.updating {
            return div()
                .flex()
                .size_full()
                .justify_center()
                .items_center()
                .bg(theme.background)
                .text_color(theme.text)
                .child("Restarting to update…");
        }
        let width = window.viewport_size().width;
        let (id, content) = match self.page {
            Page::Control => (
                "control",
                self.render_control(theme, (width * 0.8).min(px(300.)), cx),
            ),
            Page::Settings => (
                "settings",
                self.render_settings(theme, (width * 0.7).min(px(320.)), cx),
            ),
            Page::Statistics => ("statistics", self.render_statistics(theme, cx)),
        };
        let content = div()
            .flex()
            .flex_col()
            .size_full()
            .text_color(theme.text)
            .text_size(px(16.))
            .line_height(px(24.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| view.close_dropdown(cx)),
            )
            .on_scroll(cx.listener(|view, _, _, cx| view.close_dropdown(cx)))
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, _, cx| {
                let Some(menu) = view.dropdown.as_ref().and_then(|menu| menu.window) else {
                    return;
                };
                if matches!(
                    event.keystroke.key.as_str(),
                    "up" | "down" | "home" | "end" | "enter" | "space" | "escape" | "tab"
                ) {
                    let event = event.clone();
                    cx.stop_propagation();
                    cx.defer(move |cx| {
                        let _ =
                            menu.update(cx, |view, window, cx| view.key_down(&event, window, cx));
                    });
                }
            }))
            .on_action(|_: &TabNext, window, cx| window.focus_next(cx))
            .on_action(|_: &TabPrevious, window, cx| window.focus_prev(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(id)
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scrollbar.scroll)
                            .pt(px(if self.page == Page::Settings {
                                10.
                            } else {
                                20.
                            }))
                            .pb(px(10.))
                            .child(content),
                    )
                    .child(self.scrollbar.overlay(theme)),
            )
            .when(self.page != Page::Settings, |root| {
                root.child(self.render_footer(cx))
            });
        #[cfg(target_os = "linux")]
        return window_frame::render(window, theme, content);
        #[cfg(not(target_os = "linux"))]
        content.bg(theme.background)
    }
}
