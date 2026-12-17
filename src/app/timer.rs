use std::time::Instant;

use chrono::Local;
use gpui::{Context, Div, Pixels, div, prelude::*, px, rgb};

use super::{KimaierView, Page, message};
use crate::{
    data::{
        duration,
        timesheets::{Connection, get_active_timesheets, start_timesheet, stop_timesheet},
    },
    ui::appearance::{Icon, Theme, clickable, control_shadow},
};

enum TimerChange {
    Start(i64, i64),
    Stop(Vec<i64>),
}

impl KimaierView {
    pub(super) fn refresh_timer(&mut self, cx: &mut Context<Self>) {
        self.update_timer(None, cx);
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = &self.running
            && (!running.is_empty() || self.valid_selection(cx))
        {
            let change = if running.is_empty() {
                TimerChange::Start(self.selected_project_id, self.selected_activity_id)
            } else {
                TimerChange::Stop(running.iter().map(|entry| entry.id).collect())
            };
            self.update_timer(Some(change), cx);
        }
    }

    fn update_timer(&mut self, change: Option<TimerChange>, cx: &mut Context<Self>) {
        if self.updating || self.timer_changing || !self.config.is_configured() {
            return;
        }

        if change.is_none() && self.control_task.is_some() {
            return;
        }
        // A user action supersedes a pending read-only status check.
        self.control_task = None;
        self.timer_changing = change.is_some();

        let connection = Connection::from(&self.config.user);
        self.close_dropdown(cx);
        let worker = cx.background_executor().spawn(async move {
            let mut change_error = None;
            let mut known_running = None;
            match change {
                Some(TimerChange::Start(project, activity)) => {
                    let begin = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
                    match start_timesheet(&connection, &begin, project, activity) {
                        Ok(entry) => known_running = Some(vec![entry]),
                        Err(error) => change_error = Some(error),
                    }
                }
                Some(TimerChange::Stop(ids)) => {
                    for id in ids {
                        if let Err(error) = stop_timesheet(&connection, id) {
                            change_error = Some(error);
                        }
                    }
                    if change_error.is_none() {
                        known_running = Some(Vec::new());
                    }
                }
                None => {}
            }
            let result = get_active_timesheets(&connection);
            (result, known_running, change_error)
        });
        self.control_task = Some(cx.spawn(async move |entity, cx| {
            let (result, known_running, change_error) = worker.await;
            let _ = entity.update(cx, |view, cx| {
                view.control_task = None;
                view.timer_changing = false;
                view.last_status = Some(Instant::now());
                let (running, status_error) = match result {
                    Ok(running) => (Some(running), None),
                    Err(error) => (known_running, Some(error)),
                };
                if let Some(tray) = &mut view.tray {
                    tray.set_running(running.as_ref().is_some_and(|entries| !entries.is_empty()));
                }
                view.running = running;
                view.control_error = change_error.or(status_error);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn render_control(&self, theme: Theme, width: Pixels, cx: &Context<Self>) -> Div {
        if !self.config.is_configured() {
            return div()
                .w(width)
                .mx_auto()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .child(message(
                    theme,
                    "Connect to Kimai to start tracking time.",
                    false,
                ))
                .child(theme.button(
                    "Open Settings",
                    true,
                    cx.listener(|view, _, _, cx| view.go_to(Page::Settings, cx)),
                ));
        }
        let running = self.running.as_ref().is_some_and(|list| !list.is_empty());
        let seconds = self.running.as_ref().map_or(0, |list| {
            let now = Local::now();
            list.iter().map(|entry| entry.seconds_at(now)).sum()
        });
        let (icon, label, color) = if running {
            (Icon::Pause, "Stop timer", rgb(0xffa500))
        } else {
            (Icon::Play, "Start timer", rgb(0x008000))
        };
        let enabled =
            !self.timer_changing && (running || self.running.is_some() && self.valid_selection(cx));
        let timer = clickable(
            div()
                .id("timer-button")
                .aria_label(label)
                .size(width)
                .child(icon.render(width * (70. / 80.), color)),
            enabled,
            cx.listener(|view, _, _, cx| view.toggle(cx)),
        )
        .bg(theme.button)
        .rounded(px(4.))
        .shadow(control_shadow())
        .flex_shrink_0();

        let mut content = div()
            .w(width)
            .mx_auto()
            .flex()
            .flex_col()
            .items_center()
            .child(timer)
            .child(
                div()
                    .mt(px(10.))
                    .text_size(px(20.))
                    .child(duration::sec_to_hms(seconds)),
            )
            .child(div().w_full().mt(px(10.)).child(self.choices(theme, cx)));
        if self.options_task.is_some() {
            content = content.child(message(theme, "Loading projects and activities…", false));
        } else if self.options_error.is_some() {
            content = content.child(
                theme
                    .button(
                        "Reload choices",
                        true,
                        cx.listener(|view, _, _, cx| view.load_choices(cx)),
                    )
                    .mt(px(6.)),
            );
        }
        if let Some(error) = &self.control_error {
            content = content
                .child(message(theme, error, true))
                .child(theme.button(
                    "Refresh timer",
                    self.control_task.is_none(),
                    cx.listener(|view, _, _, cx| view.refresh_timer(cx)),
                ));
        } else if self.control_task.is_some() && self.running.is_none() {
            content = content.child(message(theme, "Checking timer…", false));
        }
        content
    }
}
