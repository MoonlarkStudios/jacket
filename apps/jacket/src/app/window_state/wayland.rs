//! Wayland can apply request_inner_size synchronously without sending the resize
//! event iced 0.14 needs to update its viewport. Size the surface at creation.
use iced::Size;
use smithay_client_toolkit::{
    delegate_output, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::client::{
        globals::registry_queue_init, protocol::wl_output::WlOutput, Connection, QueueHandle,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
};

pub(super) fn active() -> bool {
    // Decide once, before winit consumes and removes WAYLAND_SOCKET.
    static ACTIVE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|key| std::env::var(key).is_ok_and(|value| !value.is_empty()))
    });
    *ACTIVE
}

pub(super) fn monitor() -> Option<Size> {
    // An inherited socket belongs exclusively to the event loop.
    if std::env::var_os("WAYLAND_SOCKET").is_some() {
        return None;
    }
    let connection = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init(&connection).ok()?;
    let mut desktop = Desktop {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &queue.handle()),
    };
    queue.roundtrip(&mut desktop).ok()?;
    // The compositor chooses placement. Use bounds that fit any output.
    desktop
        .outputs
        .outputs()
        .filter_map(|output| {
            let info = desktop.outputs.info(&output)?;
            let (w, h) = info.logical_size.or_else(|| {
                let (w, h) = info.modes.iter().find(|mode| mode.current)?.dimensions;
                let scale = info.scale_factor.max(1);
                Some((w / scale, h / scale))
            })?;
            Some(Size::new(w as f32, h as f32))
        })
        .reduce(Size::min)
}

struct Desktop {
    registry: RegistryState,
    outputs: OutputState,
}

impl OutputHandler for Desktop {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl ProvidesRegistryState for Desktop {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers!(OutputState);
}

delegate_output!(Desktop);
delegate_registry!(Desktop);
