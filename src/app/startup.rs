use gpui::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, TaskExt, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};

use super::{KimaierView, Quit, TabNext, TabPrevious};
use crate::{desktop::updater, ui::text_input::TextInput};

pub(crate) fn run() {
    let application = gpui_platform::application();
    #[cfg(target_os = "macos")]
    application.on_reopen(|cx| {
        if let Some(window) = cx
            .windows()
            .into_iter()
            .find_map(|window| window.downcast::<KimaierView>())
        {
            let _ = window.update(cx, |view, window, cx| {
                window.activate_window();
                if let Some(tray) = &view.tray {
                    tray.refresh_registration();
                } else {
                    view.install_tray(window, cx);
                }
            });
        }
    });
    application.run(|cx: &mut App| {
        TextInput::bind_keys(cx);
        let quit = if cfg!(target_os = "macos") {
            "cmd-q"
        } else {
            "ctrl-q"
        };
        cx.bind_keys([
            KeyBinding::new(quit, Quit, None),
            KeyBinding::new("tab", TabNext, None),
            KeyBinding::new("shift-tab", TabPrevious, None),
        ]);
        cx.on_action(|_: &Quit, cx| {
            cx.defer(|cx| {
                let updating = cx
                    .windows()
                    .into_iter()
                    .filter_map(|window| window.downcast::<KimaierView>())
                    .any(|window| window.read(cx).is_ok_and(|view| view.updating));
                if !updating {
                    cx.quit();
                }
            });
        });
        cx.set_menus([Menu {
            name: "Kimaier".into(),
            disabled: false,
            items: vec![MenuItem::action("Quit Kimaier", Quit)],
        }]);
        let bounds = Bounds::centered(None, size(px(212.), px(370.)), cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(200.), px(280.))),
                app_id: Some("kimaier".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some("Kimaier".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                #[cfg(target_os = "macos")]
                limit_macos_width(window);
                let view = cx.new(|cx| {
                    cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                        .detach();
                    #[cfg(not(target_os = "macos"))]
                    cx.observe_window_bounds(window, |_: &mut KimaierView, window, cx| {
                        if window.viewport_size().width > MAX_WIDTH
                            && !window.is_maximized()
                            && !window.is_fullscreen()
                        {
                            window.defer(cx, |window, _| {
                                let mut content = window.viewport_size();
                                if content.width > MAX_WIDTH {
                                    content.width = MAX_WIDTH;
                                    window.resize(content);
                                }
                            });
                        }
                    })
                    .detach();
                    KimaierView::new(cx)
                });
                let owner = view.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    owner.upgrade().is_none_or(|view| !view.read(cx).updating)
                });
                view
            },
        );
        cx.spawn(async move |cx| -> gpui::Result<()> {
            let window = opening.await?;
            window.update(cx, |view, window, cx| view.install_tray(window, cx))?;
            if !updater::confirm_startup()? {
                let check = cx
                    .background_executor()
                    .spawn(async { updater::prepare_available_update() });
                match check.await {
                    Ok(Some(update)) => window.update(cx, |view, _, cx| {
                        view.pending_update = Some(update);
                        view.install_update_when_idle(cx);
                    })?,
                    Ok(None) => {}
                    Err(error) => log::warn!("Kimaier update check failed: {error}"),
                }
            }
            Ok(())
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

const MAX_WIDTH: gpui::Pixels = px(400.);

#[cfg(target_os = "macos")]
fn limit_macos_width(window: &gpui::Window) {
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // GPUI provides a live NSView for the lifetime of the borrowed window
    // handle. This runs on the main thread while GPUI creates the window.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    if let Some(window) = view.window() {
        let mut max_size = window.contentMaxSize();
        max_size.width = MAX_WIDTH.as_f32().into();
        window.setContentMaxSize(max_size);
    }
}
