//! The compositor state: windows, workspaces, layers (bar and popups) and
//! every Wayland protocol we speak.

use std::{ffi::OsString, sync::Arc, time::Instant};

use smithay::{
    wayland::seat::WaylandFocus,
    desktop::{layer_map_for_output, PopupManager, Space, Window, WindowSurfaceType},
    input::{keyboard::XkbConfig, Seat, SeatState},
    output::Output,
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction},
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::wl_surface::WlSurface,
            Display, DisplayHandle,
        },
    },
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        output::OutputManagerState,
        selection::{
            data_device::DataDeviceState, primary_selection::PrimarySelectionState,
            wlr_data_control::DataControlState,
        },
        shell::{
            wlr_layer::{Layer, WlrLayerShellState},
            xdg::{decoration::XdgDecorationState, XdgShellState},
        },
        shm::ShmState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
    },
};

use crate::CalloopData;

pub const WORKSPACES: usize = 4;

/// Windows of a hidden workspace, with where they were.
#[derive(Default)]
pub struct Hidden {
    pub windows: Vec<(Window, Point<i32, Logical>)>,
}

pub struct Wm {
    pub start_time: Instant,
    pub socket_name: OsString,
    pub display_handle: DisplayHandle,
    pub loop_handle: LoopHandle<'static, CalloopData>,
    pub loop_signal: LoopSignal,

    /// The windows of the current workspace.
    pub space: Space<Window>,
    pub workspace: usize,
    pub hidden: Vec<Hidden>,
    /// Pending redraw request for the backend.
    pub needs_redraw: bool,
    /// Super was pressed and nothing else yet: releasing it opens search.
    pub super_alone: bool,
    /// Last keyboard or pointer activity, for sleeping when idle.
    pub last_input: Instant,
    /// Minimized windows: (window, place, workspace).
    pub minimized: Vec<(Window, Point<i32, Logical>, usize)>,
    /// New windows to focus as soon as they show their first frame.
    pub pending_focus: Vec<Window>,
    pub theme: crate::theme::Theme,
    pub font: Option<fontdue::Font>,
    /// Title-bar button under the pointer.
    pub hover: Option<(Window, crate::deco::Button)>,
    /// The desktop picture of each screen.
    pub wallpapers: crate::wallpaper::Wallpapers,
    pub session_lock_state: smithay::wayland::session_lock::SessionLockManagerState,
    /// The screen is locked: only the lock screen is shown and gets input.
    pub locked: bool,
    /// When the screen was last locked or unlocked (for the animations).
    pub lock_changed: Option<Instant>,
    pub lock_surfaces: Vec<(Output, smithay::wayland::session_lock::LockSurface)>,
    /// Every plugged-in screen, lit or not.
    pub screens: Vec<crate::displays::Known>,
    /// displays.toml
    pub display_config: Vec<crate::displays::DisplayConfig>,
    /// displays.toml changed: the backend applies it after this batch of events.
    pub displays_dirty: bool,
    /// Where the bar, new windows and the lock screen go first.
    pub primary_output: Option<Output>,
    /// Game mode is on (see dock.rs).
    pub game: bool,
    /// Mice and touchpads (hardware mode), re-configured when settings change.
    pub input_devices: Vec<smithay::reexports::input::Device>,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub xdg_decoration_state: XdgDecorationState,
    pub layer_shell_state: WlrLayerShellState,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Wm>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub data_control_state: DataControlState,
    pub viewporter_state: ViewporterState,
    pub popups: PopupManager,

    pub seat: Seat<Self>,
    pub cursor_status: smithay::input::pointer::CursorImageStatus,
    /// A resize arrow to show over a window edge (None: what the app asked for).
    pub edge_cursor: Option<&'static str>,
    /// GPU buffer sharing (hardware mode only).
    pub dmabuf: Option<(smithay::wayland::dmabuf::DmabufState, smithay::wayland::dmabuf::DmabufGlobal)>,
    /// Explicit sync for GPU buffers (NVIDIA), on hardware that has it.
    pub syncobj: Option<smithay::wayland::drm_syncobj::DrmSyncobjState>,

    /// X11 apps: the window manager side of Xwayland, once it is ready.
    pub xwm: Option<smithay::xwayland::X11Wm>,
    pub xdisplay: Option<u32>,
    pub xwayland_shell_state: smithay::wayland::xwayland_shell::XWaylandShellState,
    /// X11 menus and tooltips (placed by the app itself), front last.
    pub x11_overlays: Vec<smithay::xwayland::X11Surface>,
    /// The mouse button held right now, if any (X11 apps ask to move while it is).
    pub button_down: Option<u32>,

    /// Alt+Tab list, while Alt is held.
    pub switcher: Option<crate::overview::Switcher>,
    /// Super+A: every window of the workspace side by side.
    pub overview: Option<crate::overview::Overview>,
    /// Screenshot selection, pending capture, toast and flash.
    pub shot: crate::screenshot::Shots,
    /// Windows put away by Super+D, to bring back.
    pub show_desktop: Vec<Window>,
    /// Screen sharing frames waiting for the next draw.
    pub screencopy: Vec<crate::screencopy::Pending>,
    /// The window list apps can see (for sharing one window), and its entries.
    pub foreign_toplevels: smithay::wayland::foreign_toplevel_list::ForeignToplevelListState,
    pub toplevel_handles: Vec<(Window, smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle)>,
    /// Screen/window sharing frames (ext-image-copy-capture) waiting for the next draw.
    pub capture_frames: Vec<crate::imagecopy::Pending>,
}

impl Wm {
    pub fn new(event_loop: &mut EventLoop<'static, CalloopData>, display: Display<Self>, seat_name: &str) -> Self {
        let dh = display.handle();
        let xwayland_shell_state = smithay::wayland::xwayland_shell::XWaylandShellState::new::<Self>(&dh);

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        crate::screencopy::init(&dh, &event_loop.handle());
        let foreign_toplevels = crate::imagecopy::init(&dh);
        let mut seat_state = SeatState::new();
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        let data_control_state =
            DataControlState::new::<Self, _>(&dh, Some(&primary_selection_state), |_| true);
        let viewporter_state = ViewporterState::new::<Self>(&dh);
        smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState::new::<Self, _>(&dh, |_| true);
        // Games: mouse lock and raw mouse movement.
        smithay::wayland::pointer_constraints::PointerConstraintsState::new::<Self>(&dh);
        smithay::wayland::relative_pointer::RelativePointerManagerState::new::<Self>(&dh);
        let session_lock_state = smithay::wayland::session_lock::SessionLockManagerState::new::<Self, _>(&dh, |_| true);

        let theme = crate::theme::Theme::load();
        let mut seat: Seat<Self> = seat_state.new_wl_seat(&dh, seat_name);
        let layout = XkbConfig { layout: &theme.keyboard_layout, ..XkbConfig::default() };
        seat.add_keyboard(layout, 300, 30)
            .or_else(|_| seat.add_keyboard(XkbConfig::default(), 300, 30))
            .expect("keyboard layout");
        seat.add_pointer();

        let socket_name = Self::init_wayland_listener(display, event_loop);
        let font = crate::deco::load_font(&theme.font).or_else(|| crate::deco::load_font("sans"));

        Self {
            start_time: Instant::now(),
            display_handle: dh,
            loop_handle: event_loop.handle(),
            loop_signal: event_loop.get_signal(),
            space: Space::default(),
            workspace: 0,
            hidden: (0..WORKSPACES).map(|_| Hidden::default()).collect(),
            needs_redraw: true,
            super_alone: false,
            last_input: Instant::now(),
            minimized: Vec::new(),
            pending_focus: Vec::new(),
            theme,
            font,
            hover: None,
            wallpapers: crate::wallpaper::Wallpapers::new(&event_loop.handle()),
            input_devices: Vec::new(),
            screens: Vec::new(),
            display_config: crate::displays::load(),
            displays_dirty: false,
            primary_output: None,
            game: false,
            session_lock_state,
            locked: false,
            lock_changed: None,
            lock_surfaces: Vec::new(),
            socket_name,
            compositor_state,
            xdg_shell_state,
            xdg_decoration_state,
            layer_shell_state,
            shm_state,
            output_manager_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            data_control_state,
            viewporter_state,
            popups: PopupManager::default(),
            seat,
            cursor_status: smithay::input::pointer::CursorImageStatus::default_named(),
            edge_cursor: None,
            dmabuf: None,
            syncobj: None,
            xwm: None,
            xdisplay: None,
            xwayland_shell_state,
            x11_overlays: Vec::new(),
            button_down: None,
            switcher: None,
            overview: None,
            shot: crate::screenshot::Shots { tx: crate::screenshot::init(&event_loop.handle()), ..Default::default() },
            show_desktop: Vec::new(),
            screencopy: Vec::new(),
            foreign_toplevels,
            toplevel_handles: Vec::new(),
            capture_frames: Vec::new(),
        }
    }

    fn init_wayland_listener(display: Display<Wm>, event_loop: &mut EventLoop<CalloopData>) -> OsString {
        let listening_socket = ListeningSocketSource::new_auto().expect("wayland socket");
        let socket_name = listening_socket.socket_name().to_os_string();
        let handle = event_loop.handle();
        handle
            .insert_source(listening_socket, move |client_stream, _, data| {
                let _ = data.state.display_handle.insert_client(client_stream, Arc::new(ClientState::default()));
            })
            .expect("wayland listener");
        handle
            .insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, display, data| {
                // Safety: the display is never dropped while the loop runs.
                unsafe {
                    display.get_mut().dispatch_clients(&mut data.state).unwrap();
                }
                Ok(PostAction::Continue)
            })
            .expect("wayland display source");
        socket_name
    }

    /// The main screen.
    pub fn output(&self) -> Option<Output> {
        self.primary_output.clone().filter(|o| self.space.outputs().any(|m| m == o)).or_else(|| self.space.outputs().next().cloned())
    }

    /// The part of the screen windows may use (screen minus the bar).
    pub fn usable_area(&self) -> Rectangle<i32, Logical> {
        let Some(output) = self.output() else {
            return Rectangle::from_size((1280, 720).into());
        };
        let geo = self.space.output_geometry(&output).unwrap_or_default();
        let zone = layer_map_for_output(&output).non_exclusive_zone();
        Rectangle::new(geo.loc + zone.loc, zone.size)
    }

    /// What is under the pointer: overlay and top layers (bar, popups) first,
    /// then windows, then the bottom layers.
    /// The top window is full screen: the top layer (the bar) is not drawn.
    pub fn top_layer_hidden(&self) -> bool {
        self.space.elements().last().map(crate::render::is_fullscreen).unwrap_or(false)
    }

    pub fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        if self.locked {
            return self.lock_surface_under(pos);
        }
        let output = self.space.output_under(pos).next()?.clone();
        let output_geo = self.space.output_geometry(&output)?;
        let layers = layer_map_for_output(&output);
        let in_layer = |layer: Layer| {
            layers.layer_under(layer, pos - output_geo.loc.to_f64()).and_then(|l| {
                let geo = layers.layer_geometry(l)?;
                l.surface_under(pos - output_geo.loc.to_f64() - geo.loc.to_f64(), WindowSurfaceType::ALL)
                    .map(|(s, p)| (s, (p + geo.loc + output_geo.loc).to_f64()))
            })
        };
        // Over a full-screen window the bar (top layer) is not drawn: it must
        // not take clicks either, or a click in a game opens the quick panel.
        let top_hidden = self.top_layer_hidden();
        let top = || if top_hidden { None } else { in_layer(Layer::Top) };
        if let Some(hit) = in_layer(Layer::Overlay).or_else(|| self.x11_overlay_under(pos)).or_else(top) {
            return Some(hit);
        }
        if self.modal() {
            return None;
        }
        // Windows from the top: a title bar or resize edge hides what is below,
        // widgets and wallpaper included.
        for window in self.space.elements().rev().filter(|w| !crate::deco::is_hiding(w)) {
            let Some(loc) = self.space.element_location(window) else { continue };
            if crate::deco::decorated_hit(window, pos - loc.to_f64()).is_some() {
                return None;
            }
            let render_loc = loc - window.geometry().loc;
            if let Some((s, p)) = window.surface_under(pos - render_loc.to_f64(), WindowSurfaceType::ALL) {
                return Some((s, (p + render_loc).to_f64()));
            }
        }
        in_layer(Layer::Bottom).or_else(|| in_layer(Layer::Background))
    }

    pub fn window_for_surface(&self, surface: &WlSurface) -> Option<Window> {
        self.space.elements().find(|w| w.wl_surface().as_deref() == Some(surface)).cloned()
    }

    pub fn redraw(&mut self) {
        self.needs_redraw = true;
    }
}

/// Keyboard layout from XKB_DEFAULT_LAYOUT etc, or the system default.
#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}
