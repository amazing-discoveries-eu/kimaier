use std::sync::Arc;

use gpui::{AnyWindowHandle, App, Window};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

const SHOW: &str = "kimaier-show";
const HIDE: &str = "kimaier-hide";
const QUIT: &str = "kimaier-quit";

pub struct Tray {
    icon: TrayIcon,
    idle: Icon,
    running: Icon,
    is_running: bool,
}

impl Tray {
    pub fn new(
        window: &Window,
        cx: &mut App,
        quit: fn(&mut App),
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let idle = load_icon(include_bytes!("../../icons/32x32.png"))?;
        let running = load_icon(include_bytes!("../../icons/32x32-pause.png"))?;
        let menu = Menu::new();
        menu.append_items(&[
            &MenuItem::with_id(SHOW, "Show Kimaier", true, None),
            &MenuItem::with_id(HIDE, "Hide Kimaier", true, None),
            &MenuItem::with_id(QUIT, "Quit Kimaier", true, None),
        ])?;
        let icon = TrayIconBuilder::new()
            .with_id("kimaier")
            .with_autosave_name("kimaier")
            .with_tooltip("Kimaier")
            .with_icon(idle.clone())
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .build()?;

        let handle = window.window_handle();
        Self::listen(handle, cx, quit);
        window.on_window_should_close(cx, |window, cx| {
            hide(window, cx);
            false
        });
        Ok(Self {
            icon,
            idle,
            running,
            is_running: false,
        })
    }

    fn listen(window: AnyWindowHandle, cx: &mut App, quit: fn(&mut App)) {
        let (sender, receiver) = async_channel::unbounded::<MenuEvent>();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            let _ = sender.try_send(event);
        })));
        cx.spawn(async move |cx| {
            while let Ok(event) = receiver.recv().await {
                let result = window.update(cx, |_, window, cx| match event.id.0.as_str() {
                    SHOW => {
                        cx.activate(true);
                        window.activate_window();
                    }
                    HIDE => hide(window, cx),
                    QUIT => cx.defer(quit),
                    _ => {}
                });
                if result.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    #[cfg(target_os = "macos")]
    pub fn refresh_registration(&self) {
        // AppKit sometimes loses the status item while retaining its window and image.
        // Recreate it when the user explicitly reopens the app from Finder or the Dock.
        if let Err(error) = self
            .icon
            .set_visible(false)
            .and_then(|_| self.icon.set_visible(true))
        {
            log::error!("Could not restore tray icon: {error}");
        }
    }

    pub fn set_running(&mut self, running: bool) {
        if self.is_running == running {
            return;
        }
        let icon = if running { &self.running } else { &self.idle };
        match self.icon.set_icon(Some(icon.clone())) {
            Ok(()) => self.is_running = running,
            Err(error) => log::warn!("Could not update tray icon: {error}"),
        }
    }
}

fn hide(window: &Window, cx: &App) {
    if cfg!(target_os = "macos") {
        cx.hide();
    } else {
        window.minimize_window();
    }
}

fn load_icon(bytes: &[u8]) -> Result<Icon, Box<dyn std::error::Error>> {
    let image = image::load_from_memory(bytes)?.into_rgba8();
    let (width, height) = image.dimensions();
    Ok(Icon::from_rgba_with_scale(
        image.into_raw(),
        width,
        height,
        2.0,
    )?)
}
