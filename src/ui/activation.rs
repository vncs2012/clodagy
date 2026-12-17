use eframe::egui::{self, ViewportCommand};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_surface::WlSurface},
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

pub(super) fn show_window(ctx: &egui::Context, frame: &eframe::Frame, token: String) {
    let window = frame.window_handle().ok().map(|handle| handle.as_raw());
    if let (Some(window), Ok(display)) = (window, frame.display_handle())
        && let (RawWindowHandle::Wayland(window), RawDisplayHandle::Wayland(display)) =
            (window, display.as_raw())
    {
        if token.is_empty() || activate_wayland(window, display, token).is_none() {
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        return;
    }
    if let Some(window) = window
        && activate_x11(window, &token).is_some()
    {
        return;
    }
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
}

fn activate_x11(window: RawWindowHandle, token: &str) -> Option<()> {
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};
    let timestamp = token.rsplit_once("_TIME")?.1.parse::<u32>().ok()?;
    let xid = match window {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return None,
    };
    let (connection, _) = x11rb::connect(None).ok()?;
    let root = connection.get_geometry(xid).ok()?.reply().ok()?.root;
    let atom = connection
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let event = ClientMessageEvent::new(32, xid, atom, [1, timestamp, 0, 0, 0]);
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )
        .ok()?
        .check()
        .ok()
}

fn activate_wayland(
    window: raw_window_handle::WaylandWindowHandle,
    display: raw_window_handle::WaylandDisplayHandle,
    token: String,
) -> Option<()> {
    // Both pointers belong to the live eframe window. The guest backend and proxies are scoped
    // to this call, while eframe still owns the display and the surface.
    let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
    let surface_id =
        unsafe { ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()) }
            .ok()?;
    let connection = Connection::from_backend(backend);
    let surface = WlSurface::from_id(&connection, surface_id).ok()?;
    let (globals, queue) = registry_queue_init::<Activation>(&connection).ok()?;
    let activation: Result<XdgActivationV1, _> = globals.bind(&queue.handle(), 1..=1, ());
    globals.destroy();
    let activation = activation.ok()?;
    activation.activate(token, &surface);
    activation.destroy();
    connection.flush().ok()
}

struct Activation;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Activation {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

wayland_client::delegate_noop!(Activation: ignore XdgActivationV1);
