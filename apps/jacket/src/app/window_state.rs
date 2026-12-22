//! Session-only observations. Only a normal window's dimensions are persisted,
//! in logical pixels, separately from its maximized state.
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
mod wayland;
mod work_area;

use iced::{window, Size, Task};
use serde::{Deserialize, Serialize};

pub(crate) const MINIMUM: Size = Size::new(600.0, 600.0);
const PREFERRED: Size = Size::new(1180.0, 800.0);

pub(crate) fn settings(_saved: Option<Preference>) -> window::Settings {
    #[cfg(target_os = "linux")]
    if wayland::active() {
        let available = work_area::available(wayland::monitor(), None);
        let preference = Preference::validated(_saved);
        let (size, minimum) = preference.fit(available);
        return window::Settings {
            size,
            min_size: Some(minimum),
            maximized: preference.maximized,
            ..Default::default()
        };
    }
    // Start small and hidden until the native window has a monitor and scale.
    window::Settings {
        size: MINIMUM,
        visible: false,
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Preference {
    width: u32,
    height: u32,
    maximized: bool,
}

impl Default for Preference {
    fn default() -> Self {
        Self::normal(PREFERRED)
    }
}

impl Preference {
    fn validated(saved: Option<Self>) -> Self {
        saved
            .filter(|p| p.width > 0 && p.height > 0)
            .unwrap_or_default()
    }

    fn observed(self, value: Option<Self>) -> Self {
        match value {
            Some(value) if value.maximized => Self {
                maximized: true,
                ..self
            },
            Some(value) => value,
            None => self,
        }
    }

    fn normal(size: Size) -> Self {
        Self {
            width: size.width.round() as u32,
            height: size.height.round() as u32,
            maximized: false,
        }
    }

    fn size(self) -> Size {
        Size::new(self.width as f32, self.height as f32)
    }

    fn fit(self, available: Option<Size>) -> (Size, Size) {
        let limit = available.map_or(MINIMUM, |size| {
            // Reserve at least a title bar on displays where 5% is too little.
            let height = (size.height * 0.95).min(size.height - 40.0);
            Size::new((size.width * 0.95).floor(), height.floor()).max(Size::UNIT)
        });
        (self.size().max(MINIMUM).min(limit), MINIMUM.min(limit))
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Measured(window::Id, Option<Size>),
    #[cfg(target_os = "linux")]
    Configured(window::Id, Size),
    Resized(window::Id, Size),
    Observed(u64, Option<Preference>),
}

#[derive(Default)]
pub(crate) struct State {
    id: Option<window::Id>,
    preference: Preference,
    revision: u64,
}

impl super::App {
    pub(crate) fn launch(preference: Option<Preference>) -> (Self, Task<super::Message>) {
        let (mut app, startup) = Self::new();
        let open = app.window.open(preference).map(super::Message::Window);
        (app, Task::batch([open, startup]))
    }
}

impl State {
    pub(crate) fn open(&mut self, saved: Option<Preference>) -> Task<Event> {
        self.preference = Preference::validated(saved);
        #[cfg(target_os = "linux")]
        if wayland::active() {
            return window::oldest()
                .and_then(|id| window::size(id).map(move |size| Event::Configured(id, size)));
        }
        window::oldest()
            .and_then(|id| work_area::measure(id).map(move |area| Event::Measured(id, area)))
    }

    pub(crate) fn update(&mut self, event: Event) -> Task<Event> {
        match event {
            #[cfg(target_os = "linux")]
            Event::Configured(id, size) => {
                self.id = Some(id);
                return window::set_min_size(id, Some(MINIMUM.min(size)));
            }
            Event::Measured(id, area) => {
                self.id = Some(id);
                let saved = self.preference;
                let (size, minimum) = saved.fit(area);
                let resize =
                    window::set_min_size(id, Some(minimum)).chain(window::resize(id, size));
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                let resize = resize.chain(work_area::place(id));
                let show = resize.chain(window::set_mode(id, window::Mode::Windowed));
                if saved.maximized {
                    return show.chain(window::maximize(id, true));
                }
                return show;
            }
            Event::Resized(id, size) if self.id == Some(id) => {
                self.revision += 1;
                let revision = self.revision;
                return observe(id, size).map(move |value| Event::Observed(revision, value));
            }
            Event::Observed(revision, value) if revision == self.revision => {
                self.preference = self.preference.observed(value);
            }
            _ => {}
        }
        Task::none()
    }

    // Recheck at close, including a resize or maximize immediately before Quit.
    pub(crate) fn snapshot(&self) -> Task<Option<Preference>> {
        let Some(id) = self.id else {
            return Task::done(None);
        };
        let saved = self.preference;
        window::size(id)
            .then(move |size| observe(id, size))
            .map(move |value| Some(saved.observed(value)))
    }
}

fn observe(id: window::Id, size: Size) -> Task<Option<Preference>> {
    if size.width < 1.0 || size.height < 1.0 {
        return Task::done(None);
    }
    window::mode(id).then(move |mode| {
        if mode != window::Mode::Windowed {
            return Task::done(None);
        }
        window::is_minimized(id).then(move |minimized| {
            if minimized == Some(true) {
                return Task::done(None);
            }
            window::is_maximized(id).map(move |maximized| {
                Some(Preference {
                    maximized,
                    ..Preference::normal(size)
                })
            })
        })
    })
}

const FILE: &str = "window.json";

pub(crate) fn restore(args: &[String]) -> Option<Preference> {
    if args.iter().any(|arg| arg == "--compact") {
        return Some(Preference::normal(MINIMUM));
    }
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--example" | "--screenshot"))
    {
        return None;
    }
    let root = jacket_desktop::Desktop::default_data_directory().ok()?;
    read(&root)
}

fn read(root: &std::path::Path) -> Option<Preference> {
    super::persistence::read_file(&root.join(FILE), 1024, "window settings")
        .ok()
        .flatten()
}

impl super::App {
    pub(super) fn window_event(&mut self, event: Event) -> Task<super::Message> {
        let initial = match event {
            Event::Measured(_, area) => Some(self.window.preference.fit(area).0),
            #[cfg(target_os = "linux")]
            Event::Configured(_, size) => Some(size),
            _ => None,
        };
        // Wait for the fitted width before deciding whether a sidebar fits.
        if initial.is_some() {
            self.screenshot_started = Some(std::time::Instant::now());
        }
        let size = match event {
            Event::Resized(id, size) if self.window.id == Some(id) => Some(size),
            _ => initial,
        };
        if let Some(size) = size {
            self.selection.wide = size.width >= 1000.0;
            if !self.selection.wide && self.selection.sidebar {
                self.selection.leave();
            }
        }
        self.window.update(event).map(super::Message::Window)
    }

    pub(super) fn close_native_window(&self, id: window::Id) -> Task<super::Message> {
        let Some(desktop) = self
            .desktop
            .clone()
            .filter(|_| !self.example && !self.compact)
        else {
            return window::close(id);
        };
        self.window.snapshot().then(move |snapshot| {
            let desktop = desktop.clone();
            let Some(preference) = snapshot else {
                return window::close(id);
            };
            Task::future(async move {
                let saved = tokio::task::spawn_blocking(move || {
                    super::persistence::write_preferences(&desktop, FILE, &preference)
                })
                .await;
                if !matches!(saved, Ok(Ok(()))) {
                    eprintln!("Could not save window size: {saved:?}");
                }
            })
            .discard()
            .chain(window::close(id))
        })
    }
}
