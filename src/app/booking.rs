use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, ClickEvent, Context, Div, MouseButton, Pixels, Window, WindowHandle, div,
    prelude::*, px,
};

use super::{KimaierView, Page, message};
use crate::{
    data::{
        selection,
        timesheets::{Project, load_options},
    },
    ui::{
        appearance::{Theme, clickable, control_shadow},
        dropdown::{self, Dropdown},
    },
};

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Project,
    Activity,
}

pub(super) struct OpenDropdown {
    choice: Choice,
    token: Rc<()>,
    pub(super) window: Option<WindowHandle<Dropdown>>,
}

impl KimaierView {
    pub(super) fn load_choices(&mut self, cx: &mut Context<Self>) {
        if self.options_task.is_some() {
            return;
        }
        let connection = self.connection(cx);
        self.options_error = None;
        self.close_dropdown(cx);
        let settings_user = self.form.as_ref().map(|_| self.config.user.clone());
        let worker = cx.background_executor().spawn(async move {
            let result = load_options(&connection);
            let schedule = settings_user.map(|user| {
                crate::data::timesheets::get_user(&connection).map(|profile| {
                    crate::data::statistics::WorkSchedule::from_profile(&profile, &user)
                })
            });
            (connection, result, schedule)
        });
        self.options_task = Some(cx.spawn(async move |entity, cx| {
            let (connection, result, schedule) = worker.await;
            let _ = entity.update(cx, |view, cx| {
                view.options_task = None;
                let key = selection::connection_key(&connection);
                if key == selection::connection_key(&view.connection(cx)) {
                    if let (Some(form), Some(schedule)) = (&mut view.form, schedule) {
                        match schedule {
                            Ok(schedule) => form.schedule = Some(schedule),
                            Err(error) => view.settings_message = Some(error),
                        }
                    }
                    match result {
                        Ok((projects, activities)) => {
                            view.loaded_connection_key = key;
                            view.projects = projects;
                            view.activities = activities;
                        }
                        Err(error) => view.options_error = Some(error),
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn valid_selection(&self, cx: &App) -> bool {
        self.options_task.is_none()
            && selection::valid_selection(
                &self.loaded_connection_key,
                &self.connection(cx),
                &self.projects,
                &self.activities,
                self.selected_project_id,
                self.selected_activity_id,
            )
    }

    pub(super) fn close_dropdown(&mut self, cx: &mut Context<Self>) {
        if let Some(dropdown) = self.dropdown.take() {
            if let Some(menu) = dropdown.window {
                let _ = menu.update(cx, |menu, window, cx| menu.request_close(window, cx, false));
            }
            cx.notify();
        }
    }

    fn open_dropdown(
        &mut self,
        choice: Choice,
        anchor: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let was_open = self
            .dropdown
            .as_ref()
            .is_some_and(|menu| menu.choice == choice);
        self.close_dropdown(cx);
        if was_open || !self.can_choose(cx) {
            return;
        }

        let (options, selected): (Vec<_>, _) = match choice {
            Choice::Project => (
                self.projects
                    .iter()
                    .map(|project| (project.id, project_name(project)))
                    .collect(),
                self.selected_project_id,
            ),
            Choice::Activity => (
                selection::available_activities(
                    &self.activities,
                    selection::find_project(&self.projects, self.selected_project_id),
                )
                .into_iter()
                .map(|activity| (activity.id, activity.name))
                .collect(),
                self.selected_activity_id,
            ),
        };
        if options.is_empty() {
            return;
        }

        let window_options = dropdown::window_options(window, anchor, &options, cx);
        let parent = window.window_handle();
        #[cfg(target_os = "linux")]
        let anchored = dropdown::anchored_options(&window_options, parent, anchor);

        let token = Rc::new(());
        self.dropdown = Some(OpenDropdown {
            choice,
            token: token.clone(),
            window: None,
        });
        let owner = cx.weak_entity();
        let popup_token = token.clone();
        let build = move |window: &mut Window, cx: &mut App| {
            let selection_owner = owner.clone();
            let selection_token = popup_token.clone();
            cx.new(|cx| {
                let release_owner = owner.clone();
                let release_token = popup_token;
                cx.on_release(move |_, cx| {
                    cx.defer(move |cx| {
                        let _ = release_owner.update(cx, |view, cx| {
                            view.clear_dropdown(&release_token, cx);
                        });
                    });
                })
                .detach();
                Dropdown::new(
                    options,
                    selected,
                    Box::new(move |id, cx| {
                        let _ = selection_owner.update(cx, |view, cx| {
                            if view
                                .dropdown
                                .as_ref()
                                .is_some_and(|menu| Rc::ptr_eq(&menu.token, &selection_token))
                            {
                                view.choose(choice, id, cx);
                            }
                        });
                    }),
                    parent,
                    window,
                    cx,
                )
            })
        };
        cx.spawn(async move |entity, cx| {
            #[cfg(target_os = "linux")]
            let result = match cx.open_window(anchored, build.clone()).await {
                Err(error) if error.is::<gpui::popup::PopupNotSupportedError>() => {
                    cx.open_window(window_options, build).await
                }
                result => result,
            };
            #[cfg(not(target_os = "linux"))]
            let result = cx.open_window(window_options, build).await;

            match result {
                Ok(window) => {
                    let retained = entity
                        .update(cx, |view, cx| {
                            let Some(menu) = view
                                .dropdown
                                .as_mut()
                                .filter(|menu| Rc::ptr_eq(&menu.token, &token))
                            else {
                                return false;
                            };
                            menu.window = Some(window);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !retained {
                        let _ = window
                            .update(cx, |menu, window, cx| menu.request_close(window, cx, false));
                    }
                }
                Err(error) => {
                    log::warn!("Could not open booking choices: {error}");
                    let _ = entity.update(cx, |view, cx| view.clear_dropdown(&token, cx));
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn clear_dropdown(&mut self, token: &Rc<()>, cx: &mut Context<Self>) {
        if self
            .dropdown
            .as_ref()
            .is_some_and(|menu| Rc::ptr_eq(&menu.token, token))
        {
            self.dropdown = None;
            cx.notify();
        }
    }

    fn can_choose(&self, cx: &App) -> bool {
        self.loaded_connection_key == selection::connection_key(&self.connection(cx))
            && self.options_task.is_none()
            && (self.page == Page::Settings
                || (self.page == Page::Control
                    && self.control_task.is_none()
                    && self.running.as_ref().is_some_and(Vec::is_empty)))
    }

    fn choose(&mut self, choice: Choice, id: i64, cx: &mut Context<Self>) {
        if !self.can_choose(cx) {
            return;
        }
        match choice {
            Choice::Project => {
                self.selected_project_id = id;
                let project = selection::find_project(&self.projects, id);
                self.selected_activity_id = selection::effective_activity_id(
                    &self.activities,
                    project,
                    self.selected_activity_id,
                );
            }
            Choice::Activity => self.selected_activity_id = id,
        }
        cx.notify();
    }

    pub(super) fn choices(&self, theme: Theme, cx: &Context<Self>) -> Div {
        let current = self.loaded_connection_key == selection::connection_key(&self.connection(cx));
        let project = current
            .then(|| selection::find_project(&self.projects, self.selected_project_id))
            .flatten();
        let activities = selection::available_activities(&self.activities, project);
        let project_label = project
            .map(project_name)
            .unwrap_or_else(|| "Select project".into());
        let activity_label = activities
            .iter()
            .find(|activity| activity.id == self.selected_activity_id)
            .map_or_else(
                || "Select activity".into(),
                |activity| activity.name.clone(),
            );

        let enabled = self.can_choose(cx);
        let mut section = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(if self.page == Page::Settings { 3. } else { 6. }));
        for (choice, label, has_options) in [
            (Choice::Project, project_label, !self.projects.is_empty()),
            (Choice::Activity, activity_label, !activities.is_empty()),
        ] {
            let (id, field_label) = match choice {
                Choice::Project => ("project", "Default project"),
                Choice::Activity => ("activity", "Default activity"),
            };
            if self.page == Page::Settings {
                section = section.child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(14.))
                        .text_center()
                        .child(field_label),
                );
            }
            let available = enabled && has_options;
            let anchor = Rc::new(Cell::new(None::<Bounds<Pixels>>));
            let click_anchor = anchor.clone();
            let button = clickable(
                div()
                    .id(id)
                    .aria_expanded(
                        self.dropdown
                            .as_ref()
                            .is_some_and(|menu| menu.choice == choice),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(div().flex_shrink_0().child("▾")),
                available,
                cx.listener(move |view, event: &ClickEvent, window, cx| {
                    if !matches!(event, ClickEvent::Mouse(_))
                        && let Some(bounds) = click_anchor.get()
                    {
                        view.open_dropdown(choice, bounds, window, cx);
                    }
                }),
            )
            .w_full()
            .gap(px(6.))
            .px(px(6.))
            .py(px(3.))
            .rounded(px(4.))
            .bg(theme.field)
            .shadow(control_shadow())
            .text_size(px(12.))
            .line_height(px(16.))
            .when(available, |button| {
                let anchor = anchor.clone();
                button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _, window, cx| {
                        if let Some(bounds) = anchor.get() {
                            cx.stop_propagation();
                            view.open_dropdown(choice, bounds, window, cx);
                        }
                    }),
                )
            });
            section = section.child(
                div()
                    .on_children_prepainted(move |bounds, _, _| {
                        anchor.set(bounds.first().copied());
                    })
                    .child(button),
            );
        }

        if let Some(error) = &self.options_error {
            section = section.child(message(theme, error, true));
        } else if project.is_some() && activities.is_empty() && self.options_task.is_none() {
            section = section.child(message(theme, "No activities available.", false));
        }
        section
    }
}

pub(super) fn project_name(project: &Project) -> String {
    match &project.parent_title {
        Some(parent) if !parent.is_empty() => format!("{parent} / {}", project.name),
        _ => project.name.clone(),
    }
}
