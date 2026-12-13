//! Winit 0.30 doesn't forward native Wayland drops. Listen on the window's existing display.
use eframe::egui::{self, Pos2};
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use std::{
    collections::HashSet,
    io::Read,
    os::fd::AsFd,
    os::unix::{ffi::OsStringExt, net::UnixStream},
    path::PathBuf,
    time::Duration,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    backend::Backend,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_registry::WlRegistry,
        wl_seat::WlSeat,
    },
};
const URI: &str = "text/uri-list";
struct Transfer {
    input: UnixStream,
    offer: WlDataOffer,
    pos: Pos2,
    bytes: Vec<u8>,
    start: std::time::Instant,
}
#[derive(Default)]
struct State {
    uris: HashSet<u32>,
    drag: Option<(WlDataOffer, Pos2)>,
    transfer: Option<Transfer>,
}
pub(super) struct Receiver {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    device: WlDataDevice,
    seat: WlSeat,
}
impl Receiver {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawDisplayHandle::Wayland(handle) = cc.display_handle().ok()?.as_raw() else {
            return None;
        };
        // The eframe event loop owns this display; its lifetime covers the app and our private queue.
        let connection = Connection::from_backend(unsafe {
            Backend::from_foreign_display(handle.display.as_ptr().cast())
        });
        let (globals, queue) = registry_queue_init::<State>(&connection).ok()?;
        let q = queue.handle();
        let seat = globals.bind::<WlSeat, _, _>(&q, 5..=7, ()).ok()?;
        let manager = globals
            .bind::<WlDataDeviceManager, _, _>(&q, 3..=3, ())
            .ok()?;
        let device = manager.get_data_device(&seat, &q, ());
        connection.flush().ok()?;
        Some(Self {
            connection,
            queue,
            state: State::default(),
            device,
            seat,
        })
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<(Pos2, Vec<PathBuf>)> {
        self.queue.dispatch_pending(&mut self.state).ok()?;
        let _ = self.connection.flush();
        ctx.request_repaint_after(Duration::from_millis(
            if self.state.drag.is_some() || self.state.transfer.is_some() {
                15
            } else {
                120
            },
        ));
        if let Some(mut t) = self.state.transfer.take() {
            let mut data = [0; 8192];
            loop {
                match t.input.read(&mut data) {
                    Ok(0) => break,
                    Ok(n) if t.bytes.len() + n <= 1024 * 1024 => {
                        t.bytes.extend_from_slice(&data[..n])
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && t.start.elapsed().as_secs() < 5 =>
                    {
                        let pos = t.pos;
                        self.state.transfer = Some(t);
                        return Some((pos, vec![]));
                    }
                    _ => {
                        t.offer.destroy();
                        return None;
                    }
                }
            }
            t.offer.finish();
            t.offer.destroy();
            let _ = self.connection.flush();
            let paths = String::from_utf8_lossy(&t.bytes)
                .lines()
                .filter_map(|l| l.strip_prefix("file://"))
                .filter(|s| s.starts_with('/'))
                .map(|s| {
                    PathBuf::from(std::ffi::OsString::from_vec(
                        percent_encoding::percent_decode_str(s).collect(),
                    ))
                })
                .collect();
            return Some((t.pos, paths));
        }
        self.state.drag.as_ref().map(|(_, pos)| (*pos, vec![]))
    }
}
impl Drop for Receiver {
    fn drop(&mut self) {
        self.device.release();
        self.seat.release();
        let _ = self.connection.flush();
    }
}
impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
wayland_client::delegate_noop!(State:ignore WlSeat);
wayland_client::delegate_noop!(State:ignore WlDataDeviceManager);
impl Dispatch<WlDataOffer, ()> for State {
    fn event(
        s: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && mime_type == URI
        {
            s.uris.insert(offer.id().protocol_id());
        }
    }
}
impl Dispatch<WlDataDevice, ()> for State {
    wayland_client::event_created_child!(State,WlDataDevice,[0=>(WlDataOffer,())]);
    fn event(
        s: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event::*;
        match event {
            Selection { id: Some(o) } => {
                s.uris.remove(&o.id().protocol_id());
                o.destroy();
            }
            Enter {
                serial,
                x,
                y,
                id: Some(o),
                ..
            } => {
                if s.uris.remove(&o.id().protocol_id()) {
                    o.accept(serial, Some(URI.into()));
                    o.set_actions(DndAction::Copy, DndAction::Copy);
                    s.drag = Some((o, egui::pos2(x as f32, y as f32)));
                } else {
                    o.accept(serial, None);
                    o.destroy();
                }
            }
            Motion { x, y, .. } => {
                if let Some((_, p)) = &mut s.drag {
                    *p = egui::pos2(x as f32, y as f32);
                }
            }
            Leave => {
                if let Some((o, _)) = s.drag.take() {
                    o.destroy();
                }
            }
            Drop => {
                if let Some((offer, pos)) = s.drag.take() {
                    if let Ok((input, write)) = UnixStream::pair()
                        && input.set_nonblocking(true).is_ok()
                    {
                        offer.receive(URI.into(), write.as_fd());
                        s.transfer = Some(Transfer {
                            input,
                            offer,
                            pos,
                            bytes: vec![],
                            start: std::time::Instant::now(),
                        });
                    } else {
                        offer.destroy();
                    }
                }
            }
            _ => {}
        }
    }
}
