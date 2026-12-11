use gpui::Context;

use super::{KimaierView, Page};

impl KimaierView {
    pub(super) fn install_update_when_idle(&mut self, cx: &mut Context<Self>) {
        if self.updating
            || self.page == Page::Settings
            || self.control_task.is_some()
            || self.history_task.is_some()
            || self.statistics_task.is_some()
        {
            return;
        }
        let Some(update) = self.pending_update.take() else {
            return;
        };

        self.updating = true;
        self.close_dropdown(cx);
        cx.notify();
        let install = cx
            .background_executor()
            .spawn(async move { update.install() });
        cx.spawn(async move |view, cx| match install.await {
            Ok(()) => cx.update(|cx| cx.quit()),
            Err(error) => {
                log::error!("Kimaier update failed: {error}");
                let _ = view.update(cx, |view, cx| {
                    view.updating = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
