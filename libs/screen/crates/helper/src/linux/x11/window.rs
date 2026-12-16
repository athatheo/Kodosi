use std::collections::HashMap;

use screen::link::{Window as Source, WindowId};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    protocol::{
        composite::{ConnectionExt as _, Redirect},
        res::{ClientIdMask, ClientIdSpec, ConnectionExt as _},
        xinput::{self, ConnectionExt as _, XIEventMask},
        xproto::{
            Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _,
            EventMask, MapState, Pixmap, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
};

use super::Monitor;

fn supports_windows(x: &RustConnection) -> Option<()> {
    let composite = x.composite_query_version(0, 4).ok()?.reply().ok()?;
    let res = x.res_query_version(1, 2).ok()?.reply().ok()?;
    ((composite.major_version, composite.minor_version) >= (0, 2)
        && (res.server_major, res.server_minor) >= (1, 2))
        .then_some(())
}

// The EWMH PID is supplied by the client. Require the X server to agree.
fn owner(x: &RustConnection, window: Window) -> Option<u32> {
    let mask = ClientIdMask::LOCAL_CLIENT_PID;
    let reply = x
        .res_query_client_ids(&[ClientIdSpec {
            client: window,
            mask,
        }])
        .ok()?
        .reply()
        .ok()?;
    let [id] = reply.ids.as_slice() else {
        return None;
    };
    let [pid] = id.value.as_slice() else {
        return None;
    };
    (id.spec.mask == mask && *pid != 0 && *pid != std::process::id()).then_some(*pid)
}

pub(super) fn pixmap(x: &RustConnection, target: WindowId, size: Monitor) -> Option<(Pixmap, u8)> {
    supports_windows(x)?;
    let window = Window::try_from(target.native).ok()?;
    if owner(x, window)? != target.pid {
        return None;
    }
    x.composite_redirect_window(window, Redirect::AUTOMATIC)
        .ok()?
        .check()
        .ok()?;
    let pixmap = x.generate_id().ok()?;
    x.composite_name_window_pixmap(window, pixmap)
        .ok()?
        .check()
        .ok()?;
    let geometry = x.get_geometry(pixmap).ok()?.reply().ok()?;
    (geometry.width == size.width
        && geometry.height == size.height
        && matches!(geometry.depth, 24 | 32)
        && owner(x, window)? == target.pid)
        .then_some((pixmap, geometry.depth))
}

pub(super) struct Catalog {
    root: Window,
    active: Atom,
    stacking: Atom,
    pid: Atom,
    title: Atom,
    utf8: Atom,
    ids: HashMap<Window, WindowId>,
    next: u32,
}

impl Catalog {
    pub(super) fn open(x: &RustConnection, root: Window) -> Option<Self> {
        supports_windows(x)?;
        let atom = |name: &[u8]| Some(x.intern_atom(false, name).ok()?.reply().ok()?.atom);
        Some(Self {
            root,
            active: atom(b"_NET_ACTIVE_WINDOW")?,
            stacking: atom(b"_NET_CLIENT_LIST_STACKING")?,
            pid: atom(b"_NET_WM_PID")?,
            title: atom(b"_NET_WM_NAME")?,
            utf8: atom(b"UTF8_STRING")?,
            ids: HashMap::new(),
            next: 0,
        })
    }

    pub(super) fn forget(&mut self, window: Window) -> bool {
        self.ids.remove(&window).is_some()
    }

    pub(super) fn list(&mut self, x: &RustConnection) -> Vec<Source> {
        let mut previous = std::mem::take(&mut self.ids);
        let Some(reply) = x
            .get_property(false, self.root, self.stacking, AtomEnum::WINDOW, 0, 512)
            .ok()
            .and_then(|asked| asked.reply().ok())
        else {
            return Vec::new();
        };
        let mut windows = Vec::new();
        for window in reply.value32().into_iter().flatten() {
            if window == self.root || self.ids.contains_key(&window) {
                continue;
            }
            let Some(mut source) = self.describe(x, window) else {
                continue;
            };
            source.id = match previous.remove(&window).filter(|old| old.pid == source.pid) {
                Some(old) => old.id,
                None => {
                    let Some(next) = self.next.checked_add(1) else {
                        break;
                    };
                    let mask =
                        ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
                    if !x
                        .change_window_attributes(window, &mask)
                        .is_ok_and(|c| c.check().is_ok())
                    {
                        continue;
                    }
                    self.next = next;
                    next
                }
            };
            self.ids.insert(window, source.identity());
            windows.push(source);
        }
        windows.sort_unstable_by_key(|source| source.id);
        windows
    }

    fn describe(&self, x: &RustConnection, window: Window) -> Option<Source> {
        let pid = x
            .get_property(false, window, self.pid, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?
            .value32()?
            .next()?;
        let bounds = self.bounds(x, window, pid)?;
        let text = |name: Atom, kind: Atom| {
            let property = x
                .get_property(false, window, name, kind, 0, 256)
                .ok()?
                .reply()
                .ok()?;
            (property.format == 8).then(|| String::from_utf8_lossy(&property.value).into_owned())
        };
        let title = text(self.title, self.utf8)
            .or_else(|| text(AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()))?;
        let class = text(AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into())?;
        let app = class.trim_end_matches('\0').rsplit('\0').next()?;
        if app.is_empty() || title.trim().is_empty() {
            return None;
        }
        Some(Source {
            id: 0,
            native: u64::from(window),
            pid,
            app: app.to_owned(),
            title,
            x: f64::from(bounds.x),
            y: f64::from(bounds.y),
            width: f64::from(bounds.width),
            height: f64::from(bounds.height),
            scale: 1.0,
        })
    }

    fn bounds(&self, x: &RustConnection, window: Window, pid: u32) -> Option<Monitor> {
        let attrs = x.get_window_attributes(window).ok()?.reply().ok()?;
        if attrs.map_state != MapState::VIEWABLE
            || attrs.override_redirect
            || attrs.class != WindowClass::INPUT_OUTPUT
            || owner(x, window)? != pid
        {
            return None;
        }
        let geo = x.get_geometry(window).ok()?.reply().ok()?;
        if geo.root != self.root
            || geo.border_width != 0
            || !matches!(geo.depth, 24 | 32)
            || geo.width < 64
            || geo.height < 64
            || geo.width > 16384
            || geo.height > 16384
        {
            return None;
        }
        let point = x
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        point.same_screen.then_some(Monitor {
            x: point.dst_x,
            y: point.dst_y,
            width: geo.width,
            height: geo.height,
        })
    }

    pub(super) fn current(&self, x: &RustConnection, target: WindowId) -> Option<Monitor> {
        let window = Window::try_from(target.native).ok()?;
        if self.ids.get(&window) != Some(&target) {
            return None;
        }
        self.bounds(x, window, target.pid)
    }

    /// Asks the window manager to bring the window to the front and give it the keyboard.
    pub(super) fn activate(&self, x: &RustConnection, target: WindowId) -> Option<()> {
        // The window manager holds back an app that asks, but not a pager.
        const PAGER: u32 = 2;
        let window = Window::try_from(target.native).ok()?;
        let ask = ClientMessageEvent::new(32, window, self.active, [PAGER, CURRENT_TIME, 0, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        x.send_event(false, self.root, mask, ask).ok()?.check().ok()
    }

    /// Whether input at this point of the screen reaches the window, and no other on top of it.
    pub(super) fn under(&self, x: &RustConnection, target: WindowId, at: (i16, i16)) -> bool {
        let mut window = self.root;
        for _ in 0..32 {
            let Some(found) = x
                .translate_coordinates(self.root, window, at.0, at.1)
                .ok()
                .and_then(|asked| asked.reply().ok())
            else {
                return false;
            };
            if found.child == NONE || u64::from(found.child) == target.native {
                return found.child != NONE;
            }
            window = found.child;
        }
        false
    }

    pub(super) fn listen(&self, x: &RustConnection, motion: bool) -> Option<()> {
        // Raw events name the device that they come from since version 2.1.
        x.xinput_xi_query_version(2, 2).ok()?.reply().ok()?;
        let presses = XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_BUTTON_PRESS;
        let events = if motion {
            presses | XIEventMask::RAW_MOTION
        } else {
            presses
        };
        self.select_events(x, vec![events])
    }

    pub(super) fn unlisten(&self, x: &RustConnection) -> Option<()> {
        self.select_events(x, Vec::new())
    }

    fn select_events(&self, x: &RustConnection, events: Vec<XIEventMask>) -> Option<()> {
        let mask = xinput::EventMask {
            deviceid: xinput::Device::ALL_MASTER.into(),
            mask: events,
        };
        x.xinput_xi_select_events(self.root, &[mask])
            .ok()?
            .check()
            .ok()
    }
}

/// Whether a program made this input and not a hand. This helper and the agent's driver use
/// the XTEST devices, and the driver can also plug in a pointer of its own.
pub(super) fn injected(x: &RustConnection, device: u16) -> bool {
    x.xinput_xi_query_device(device)
        .ok()
        .and_then(|asked| asked.reply().ok())
        .is_some_and(|reply| {
            reply.infos.iter().any(|info| {
                info.name.windows(5).any(|part| part == b"XTEST")
                    || info.name.ends_with(b" uinput pointer")
            })
        })
}

pub(super) fn focused(x: &RustConnection, target: WindowId) -> bool {
    let Some(focus) = x.get_input_focus().ok().and_then(|c| c.reply().ok()) else {
        return false;
    };
    let mut window = focus.focus;
    for _ in 0..32 {
        if u64::from(window) == target.native {
            return true;
        }
        if window == NONE {
            break;
        }
        let Some(tree) = x.query_tree(window).ok().and_then(|c| c.reply().ok()) else {
            break;
        };
        window = tree.parent;
    }
    false
}
