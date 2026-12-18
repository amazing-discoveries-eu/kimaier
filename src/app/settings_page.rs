use gpui::{App, Context, Div, Entity, Pixels, Subscription, div, prelude::*, px, rgba};

use super::{KimaierView, Page, booking::project_name, message};
use crate::{
    data::{
        cache_dir, config_path, selection,
        settings::{self, Config, User},
        statistics::{REGIONS, WorkSchedule, rebuild_history},
        timesheets::Connection,
    },
    ui::{
        appearance::{Theme, control_shadow},
        text_input::TextInput,
    },
};

const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

pub(super) struct SettingsForm {
    url: Entity<TextInput>,
    token: Entity<TextInput>,
    hours: Entity<TextInput>,
    start: Entity<TextInput>,
    region: Entity<TextInput>,
    pub(super) schedule: Option<WorkSchedule>,
    days: Vec<String>,
    _connection_observers: [Subscription; 2],
}

impl SettingsForm {
    pub(super) fn new(user: &User, cx: &mut Context<KimaierView>) -> Self {
        let url = cx.new(|cx| TextInput::new(&user.api_url, "API URL", false, cx));
        let token = cx.new(|cx| TextInput::new(&user.api_token, "API Token", true, cx));
        let observers = [&url, &token].map(|input| {
            cx.observe(input, |view, _, cx| {
                if view.loaded_connection_key != selection::connection_key(&view.connection(cx)) {
                    view.close_dropdown(cx);
                    view.options_error = None;
                    if let Some(form) = &mut view.form {
                        form.schedule = None;
                    }
                }
                cx.notify();
            })
        });
        Self {
            url,
            token,
            hours: cx.new(|cx| {
                let hours = (user.week_hours > 0.).then(|| user.week_hours.to_string());
                TextInput::new(
                    hours.as_deref().unwrap_or_default(),
                    "Hours per Week",
                    false,
                    cx,
                )
            }),
            start: cx.new(|cx| {
                TextInput::new(&user.work_start, "Work start", false, cx).date_placeholder()
            }),
            region: cx.new(|cx| {
                TextInput::new(user.state.as_deref().unwrap_or(""), "NATIONAL", false, cx)
            }),
            schedule: None,
            days: user.work_days.clone(),
            _connection_observers: observers,
        }
    }

    pub(super) fn connection(&self, cx: &App) -> Connection {
        Connection {
            api_url: self
                .url
                .read(cx)
                .value()
                .trim()
                .trim_end_matches('/')
                .to_owned(),
            api_token: self.token.read(cx).value().trim().to_owned(),
        }
    }

    fn user(&self, mut user: User, cx: &App) -> Result<User, String> {
        let connection = self.connection(cx);
        let url = reqwest::Url::parse(&connection.api_url).ok();
        if !url.is_some_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        }) || connection.api_token.is_empty()
        {
            return Err("Enter a Kimai URL and API token.".into());
        }

        let hours: f64 = self
            .hours
            .read(cx)
            .value()
            .trim()
            .replace(',', ".")
            .parse()
            .unwrap_or(0.);
        let days: Vec<_> = WEEKDAYS
            .into_iter()
            .filter(|day| self.days.iter().any(|selected| selected == day))
            .map(str::to_owned)
            .collect();
        let region = self.region.read(cx).value().trim().to_ascii_uppercase();
        if !region.is_empty() && !REGIONS.contains(&region.as_str()) {
            return Err("Enter a German state code, NATIONAL or NONE.".into());
        }
        user.state = (!region.is_empty()).then_some(region);
        user.work_start = self.start.read(cx).value().trim().to_owned();
        user.api_url = connection.api_url;
        user.api_token = connection.api_token;
        user.week_hours = hours;
        user.work_days = days;
        Ok(user)
    }
}

impl KimaierView {
    fn rebuild_history(&mut self, cx: &mut Context<Self>) {
        if self.updating || self.history_task.is_some() || self.statistics_task.is_some() {
            return;
        }
        let Some(form) = &self.form else { return };
        let user = match form.user(self.config.user.clone(), cx) {
            Ok(user) => user,
            Err(error) => {
                self.history_message = Some(error);
                cx.notify();
                return;
            }
        };
        let worker = cx
            .background_executor()
            .spawn(async move { rebuild_history(&user, &cache_dir()?) });
        self.history_message = None;
        self.history_task = Some(cx.spawn(async move |entity, cx| {
            let result = worker.await;
            let _ = entity.update(cx, |view, cx| {
                view.history_task = None;
                view.history_message =
                    Some(result.map_or_else(|error| error, |_| "History updated.".into()));
                view.last_statistics = None;
                view.statistics = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let result = (|| {
            let mut user = self
                .form
                .as_ref()
                .unwrap()
                .user(self.config.user.clone(), cx)?;
            if self.control_task.is_some()
                || self.statistics_task.is_some()
                || self.history_task.is_some()
            {
                return Err("Wait for the current Kimai request to finish.".into());
            }
            if !self.valid_selection(cx) {
                return Err("Load choices and select a default project and activity.".into());
            }
            let project =
                selection::find_project(&self.projects, self.selected_project_id).unwrap();
            let activities = selection::available_activities(&self.activities, Some(project));
            let activity = activities
                .iter()
                .find(|item| item.id == self.selected_activity_id)
                .unwrap();
            user.project_id = project.id;
            user.project = Some(project_name(project));
            user.activity_id = activity.id;
            user.activity = Some(activity.name.clone());
            let config = Config { user };
            settings::save(&config_path()?, &config)?;
            Ok(config)
        })();

        match result {
            Ok(config) => {
                if selection::connection_key(&Connection::from(&config.user))
                    != selection::connection_key(&Connection::from(&self.config.user))
                {
                    self.running = None;
                }
                self.config = config;
                self.statistics = None;
                self.last_statistics = None;
                self.go_to(Page::Control, cx);
            }
            Err(error) => {
                self.settings_message = Some(error);
                cx.notify();
            }
        }
    }

    pub(super) fn render_settings(&self, theme: Theme, width: Pixels, cx: &Context<Self>) -> Div {
        let form = self.form.as_ref().unwrap();
        let fields = div()
            .w(width)
            .flex()
            .flex_col()
            .gap(px(4.))
            .items_center()
            .child(form.token.clone())
            .child(form.url.clone())
            .child(self.choices(theme, cx))
            .child(theme.button(
                if self.options_task.is_some() {
                    "Loading…"
                } else {
                    "Load choices"
                },
                self.options_task.is_none(),
                cx.listener(|view, _, _, cx| view.load_choices(cx)),
            ))
            .child(field("Public holidays (state code)", &form.region))
            .when(
                form.schedule
                    .as_ref()
                    .is_some_and(|schedule| schedule.needs_hours),
                |fields| fields.child(form.hours.clone()),
            )
            .when(
                form.schedule
                    .as_ref()
                    .is_some_and(|schedule| schedule.needs_start),
                |fields| fields.child(field("Work start", &form.start)),
            );

        let days = div()
            .flex()
            .rounded(px(4.))
            .overflow_hidden()
            .shadow(control_shadow())
            .children(WEEKDAYS.map(|day| {
                let active = form.days.iter().any(|item| item == day);
                theme
                    .button(
                        day,
                        true,
                        cx.listener(move |view, _, _, cx| {
                            let days = &mut view.form.as_mut().unwrap().days;
                            if let Some(index) = days.iter().position(|item| item == day) {
                                days.remove(index);
                            } else {
                                days.push(day.to_owned());
                            }
                            cx.notify();
                        }),
                    )
                    .size(px(25.))
                    .rounded_none()
                    .shadow_none()
                    .p(px(0.))
                    .when(active, |day| day.bg(rgba(0x892be285)))
            }));

        let mut content = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(fields)
            .when(
                form.schedule
                    .as_ref()
                    .is_some_and(|schedule| schedule.needs_days),
                |content| content.child(days),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        theme
                            .button(
                                "Cancel",
                                true,
                                cx.listener(|view, _, _, cx| view.go_to(Page::Control, cx)),
                            )
                            .w(px(80.)),
                    )
                    .child(
                        theme
                            .button(
                                "Save",
                                true,
                                cx.listener(|view, _, _, cx| view.save_settings(cx)),
                            )
                            .w(px(80.)),
                    ),
            )
            .child(theme.button(
                if self.history_task.is_some() {
                    "Updating history…"
                } else {
                    "Reload history"
                },
                self.history_task.is_none() && self.statistics_task.is_none(),
                cx.listener(|view, _, _, cx| view.rebuild_history(cx)),
            ));
        if let Some(value) = &self.settings_message {
            content = content.child(message(theme, value, true));
        }
        if let Some(value) = &self.history_message {
            content = content.child(message(theme, value, false));
        }
        content
            .child(div().w(width).text_center().child(message(
                theme,
                "Reload past months after editing or deleting older timesheets in Kimai.",
                false,
            )))
            .child(message(
                theme,
                &format!("Kimaier v{}", env!("CARGO_PKG_VERSION")),
                false,
            ))
    }
}

fn field(label: &'static str, input: &Entity<TextInput>) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(3.))
        .text_size(px(12.))
        .line_height(px(14.))
        .child(label)
        .child(input.clone())
}
