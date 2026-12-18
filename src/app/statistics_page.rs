use std::time::Instant;

use chrono::Local;
use gpui::{Context, Div, div, prelude::*, px};

use super::{KimaierView, message};
use crate::{
    data::{cache_dir, statistics::Statistics},
    ui::appearance::Theme,
};

impl KimaierView {
    pub(super) fn refresh_statistics(&mut self, cx: &mut Context<Self>) {
        if self.statistics_task.is_some() || self.history_task.is_some() {
            return;
        }
        let user = self.config.user.clone();
        let now = Local::now();
        let worker = cx
            .background_executor()
            .spawn(async move { Statistics::load(&user, now, &cache_dir()?) });
        self.statistics_task = Some(cx.spawn(async move |entity, cx| {
            let result = worker.await;
            let _ = entity.update(cx, |view, cx| {
                view.statistics_task = None;
                let (stats, error) = match result {
                    Ok(stats) => (Some(stats), None),
                    Err(error) => (None, Some(error)),
                };
                view.statistics = stats;
                view.statistics_error = error;
                view.last_statistics = Some(Instant::now());
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn render_statistics(&self, theme: Theme, cx: &Context<Self>) -> Div {
        let mut content = div().w(px(165.)).max_w_full().mx_auto().flex().flex_col();
        if let Some(error) = &self.statistics_error {
            content = content
                .child(message(theme, error, true))
                .child(theme.button(
                    "Retry",
                    self.statistics_task.is_none(),
                    cx.listener(|view, _, _, cx| view.refresh_statistics(cx)),
                ));
        } else if let Some(stats) = &self.statistics {
            content = content
                .children(stats.rows(Local::now()).into_iter().map(|(label, value)| {
                    div()
                        .flex()
                        .line_height(px(24.))
                        .child(
                            div()
                                .w(px(80.))
                                .flex_shrink_0()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(format!("{label}:")),
                        )
                        .child(if let Some(hours) = value.strip_suffix(" h") {
                            hours.trim_end_matches('0').trim_end_matches('.').to_owned()
                        } else {
                            value
                        })
                }))
                .when(!stats.has_balance(), |content| {
                    content.child(message(
                        theme,
                        "Complete the missing work schedule in Settings.",
                        false,
                    ))
                });
        } else {
            content = content.child(message(theme, "Loading statistics…", false));
        }
        content
    }
}
