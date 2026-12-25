use smithay::{
    delegate_output, output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    wayland::output::OutputHandler,
    input::{pointer::{ButtonEvent, MotionEvent}, touch, keyboard::FilterResult},
    backend::input::{ButtonState, KeyState},
    utils::SERIAL_COUNTER,
};
impl OutputHandler for App {}
delegate_output!(App);
// Adapted from Smithay 0.7 examples/minimal.rs (MIT).
use std::{os::unix::io::OwnedFd, time::Instant};
use smithay::{
    backend::allocator::{
        dmabuf::Dmabuf,
        Format, Fourcc, Modifier,
    },
    wayland::{
        compositor::{with_states, BufferAssignment},
        dmabuf::{get_dmabuf, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        shm::with_buffer_contents,
    },
    delegate_compositor, delegate_data_device, delegate_dmabuf, delegate_seat, delegate_shm, delegate_xdg_shell,
    input::{Seat, SeatHandler, SeatState},
    reexports::wayland_server::{protocol::wl_seat, Display},
    utils::Serial,
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState,
            SurfaceAttributes, 
        },
        selection::{
            data_device::{ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler},
            SelectionHandler,
        },
        shell::xdg::{PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState},
        shm::{ShmHandler, ShmState},
    },
};
use wayland_protocols::xdg::shell::server::xdg_toplevel;
use wayland_server::{
    backend::{ClientData, ClientId, DisconnectReason},
    protocol::{
        wl_buffer,
        wl_surface::WlSurface,
    },
    Client, Resource, protocol::wl_shm,
};


fn buf_key(buffer: &wl_buffer::WlBuffer) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    buffer.id().hash(&mut h);
    h.finish()
}

impl BufferHandler for App {
    fn buffer_destroyed(&mut self, buffer: &wl_buffer::WlBuffer) {
        self.evicted.push(buf_key(buffer));
    }
}

impl XdgShellHandler for App {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.configure(&surface);
    }

    fn new_popup(&mut self, _surface: PopupSurface, _positioner: PositionerState) {
        _surface.send_popup_done();
    }

    fn grab(&mut self, _surface: PopupSurface, _seat: wl_seat::WlSeat, _serial: Serial) {
        // Handle popup grab here
    }

    fn reposition_request(&mut self, _surface: PopupSurface, _positioner: PositionerState, _token: u32) {
        // Handle popup reposition here
    }
}

impl SelectionHandler for App {
    type SelectionUserData = ();
}

impl DataDeviceHandler for App {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for App {}
impl ServerDndGrabHandler for App {
    fn send(&mut self, _mime_type: String, _fd: OwnedFd, _seat: Seat<Self>) {}
}

impl CompositorHandler for App {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        let assignment = with_states(surface, |states| {
            let mut cache = states.cached_state.get::<SurfaceAttributes>();
            let attrs = cache.current();
            attrs.damage.clear();
            attrs.buffer.take()
        });
        let active = self.xdg_shell_state.toplevel_surfaces().last()
            .is_some_and(|top| top.wl_surface() == surface);
        match assignment {
            Some(BufferAssignment::NewBuffer(buffer)) => {
                if active {
                    self.scale = with_states(surface, |states| states.cached_state.get::<SurfaceAttributes>().current().buffer_scale.max(1));
                    let mut handled = false;
                    if let Ok(dmabuf) = get_dmabuf(&buffer) {
                        let dmabuf = dmabuf.clone();
                        use smithay::backend::allocator::Buffer as _;
                        let w = dmabuf.size().w.max(1) as usize;
                        let h = dmabuf.size().h.max(1) as usize;
                        self.frame = Some(FrameBuffer::Dmabuf {
                            surface: surface.clone(),
                            buffer: buffer.clone(),
                            dmabuf,
                            width: w,
                            height: h,
                        });
                        handled = true;
                    }
                    if !handled {
                        let mut storage = match self.frame.take() {
                            Some(FrameBuffer::Shm { pixels, .. }) => pixels,
                            _ => Vec::new(),
                        };
                        self.frame = with_buffer_contents(&buffer, |ptr, len, meta| {
                            let (w,h,stride,offset) = (usize::try_from(meta.width).ok()?,
                                usize::try_from(meta.height).ok()?, usize::try_from(meta.stride).ok()?,
                                usize::try_from(meta.offset).ok()?);
                            if w == 0 || h == 0 || w*h > 16_777_216 || stride < w*4
                                || offset + (h-1)*stride + w*4 > len
                                || !matches!(meta.format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888) {
                                return None;
                            }
                            storage.resize(w*h,0);
                            let mut pixels = storage;
                            for y in 0..h {
                                // Copy only while the pool is mapped. Never retain a shared slice.
                                unsafe {
                                    std::ptr::copy_nonoverlapping(ptr.add(offset+y*stride),
                                        pixels.as_mut_ptr().add(y*w).cast::<u8>(), w*4);
                                }
                            }
                            // BGRA->RGBA swizzle runs in the GLES3 fragment shader (zero CPU loop).
                            Some(FrameBuffer::Shm {
                                surface: surface.clone(),
                                width: w,
                                height: h,
                                pixels,
                            })
                        }).ok().flatten();
                        buffer.release();
                    }
                    if let Some(kbd) = self.seat.get_keyboard() {
                        if kbd.current_focus().as_ref() != Some(surface) {
                            kbd.set_focus(self, Some(surface.clone()), SERIAL_COUNTER.next_serial());
                            self.output.enter(surface);
                        }
                    }
                    self.dirty = true;
                } else {
                    buffer.release();
                }
            }
            Some(BufferAssignment::Removed) if active => {
                self.frame = None;
                self.dirty = true;
            }
            _ => {}
        }
        if !self.pending.contains(surface) {
            self.pending.push(surface.clone());
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl SeatHandler for App {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, _seat: &Seat<Self>, focused: Option<&WlSurface>) {
        self.ime.focus(focused.cloned());
    }
    fn cursor_image(&mut self, _seat: &Seat<Self>, _image: smithay::input::pointer::CursorImageStatus) {}
}

pub enum FrameBuffer {
    Shm {
        surface: WlSurface,
        width: usize,
        height: usize,
        pixels: Vec<u32>,
    },
    Dmabuf {
        surface: WlSurface,
        buffer: wl_buffer::WlBuffer,
        dmabuf: Dmabuf,
        width: usize,
        height: usize,
    },
}

impl FrameBuffer {
    fn surface(&self) -> &WlSurface {
        match self {
            FrameBuffer::Shm { surface, .. } | FrameBuffer::Dmabuf { surface, .. } => surface,
        }
    }
    fn dims(&self) -> (usize, usize) {
        match self {
            FrameBuffer::Shm { width, height, .. } | FrameBuffer::Dmabuf { width, height, .. } => {
                (*width, *height)
            }
        }
    }
}

pub struct App {
    pub ime: Ime,
    compositor_state: CompositorState,
    xdg_shell_state: XdgShellState,
    shm_state: ShmState,
    seat_state: SeatState<Self>,
    data_device_state: DataDeviceState,

    seat: Seat<Self>,
    output: Output,
    pointer_id: Option<i32>,
    scale: i32,
    dma: DmabufState,
    size: (i32,i32),
    start: Instant,
    pending: Vec<WlSurface>,
    evicted: Vec<u64>,
    frame: Option<FrameBuffer>,
    dirty: bool,
}


impl App {
    pub fn new(display: &Display<Self>) -> Self {
        let dh = display.handle();
        let mut seat_state = SeatState::new();
        dh.create_global::<Self, ZwpTextInputManagerV3, _>(1, ());
        let output = Output::new("Android-1".into(), PhysicalProperties {
            size: (0,0).into(), subpixel: Subpixel::Unknown, make: "Android".into(), model: "SurfaceView".into(),
        });
        output.create_global::<Self>(&dh);
        let mut seat = seat_state.new_wl_seat(&dh, "android");
        seat.add_pointer();
        seat.add_touch();
        if let Err(err) = seat.add_keyboard(Default::default(), 400, 25) {
            log::error!("keyboard: {err:?}");
        }
        let mut dma = DmabufState::new();
        let mut formats = Vec::new();
        for code in [Fourcc::Argb8888, Fourcc::Xrgb8888, Fourcc::Abgr8888, Fourcc::Xbgr8888] {
            for modifier in [Modifier::Linear, Modifier::Invalid] {
                formats.push(Format { code, modifier });
            }
        }
        dma.create_global::<Self>(&dh, formats);
        Self {
            compositor_state: CompositorState::new::<Self>(&dh),
            xdg_shell_state: XdgShellState::new::<Self>(&dh),
            shm_state: ShmState::new::<Self>(&dh, vec![]),
            data_device_state: DataDeviceState::new::<Self>(&dh),
            ime: Ime::default(),
            seat, output, pointer_id: None, scale: 1,
            seat_state,
            dma,
            size: (0,0), start: Instant::now(), pending: vec![], evicted: vec![], frame: None, dirty: false,
        }
    }

    fn configure(&self, top: &ToplevelSurface) {
        top.with_pending_state(|state| {
            state.states.set(xdg_toplevel::State::Activated);
            state.states.set(xdg_toplevel::State::Fullscreen);
            if self.size.0 > 0 && self.size.1 > 0 {
                state.size = Some(self.size.into());
            }
        });
        top.send_configure();
    }

    pub fn resize(&mut self, size: (i32,i32)) {
        self.dirty = true;
        if size != self.size {
            self.size = size;
            let mode = Mode { size: size.into(), refresh: 120000 };
            let old = self.output.current_mode();
            self.output.change_current_state(Some(mode), None, Some(Scale::Integer(1)), Some((0,0).into()));
            self.output.set_preferred(mode);
            if let Some(previous) = old { self.output.delete_mode(previous); }
            for top in self.xdg_shell_state.toplevel_surfaces() {
                self.configure(top);
            }
        }
    }

    pub fn key(&mut self, code: u32, down: bool) {
        let Some(kbd) = self.seat.get_keyboard() else { return };
        let state = if down { KeyState::Pressed } else { KeyState::Released };
        let time = self.start.elapsed().as_millis() as u32;
        kbd.input::<(),_>(self, (code+8).into(), state, SERIAL_COUNTER.next_serial(), time,
            |_,_,_| FilterResult::Forward);
    }

    pub fn touch(&mut self, action: i32, id: i32, x: f32, y: f32) {
        let Some(frame) = &self.frame else { return };
        let surface = frame.surface();
        let (w, h) = frame.dims();
        let (vw,vh) = self.size;
        if vw<=0 || vh<=0 || w==0 || h==0 || !surface.is_alive() { return; }
        let location = ((x as f64 * w as f64 / vw as f64) / self.scale as f64,
            (y as f64 * h as f64 / vh as f64) / self.scale as f64).into();
        let focus = Some((surface.clone(), (0.,0.).into()));
        let time = self.start.elapsed().as_millis() as u32;
        let serial = SERIAL_COUNTER.next_serial();
        let slot = Some(id as u32).into();
        if let Some(t) = self.seat.get_touch() {
            match action {
                0 => {
                    t.down(self,focus.clone(),&touch::DownEvent{slot,location,serial,time});
                    t.frame(self);
                }
                1 => {
                    // Android UP carries a final position, wl_touch.up only carries the slot.
                    t.motion(self,focus.clone(),&touch::MotionEvent{slot,location,time});
                    t.up(self,&touch::UpEvent{slot,serial,time});
                    t.frame(self);
                }
                // Batch all pointers in ACTION_MOVE into one wl_touch.frame via touch_frame().
                2 => t.motion(self,focus.clone(),&touch::MotionEvent{slot,location,time}),
                3 => {
                    t.cancel(self);
                    t.frame(self);
                }
                _ => {}
            }
        }
        if action==0 && self.pointer_id.is_none() { self.pointer_id=Some(id); }
        if self.pointer_id!=Some(id) && action!=3 { return; }
        if let Some(p) = self.seat.get_pointer() {
            if action!=3 { p.motion(self,focus,&MotionEvent{location,serial,time}); }
            if action!=2 && self.pointer_id.is_some() {
                let state=if action==0 { ButtonState::Pressed } else { ButtonState::Released };
                p.button(self,&ButtonEvent{serial:SERIAL_COUNTER.next_serial(),time,button:0x110,state});
                if action!=0 { self.pointer_id=None; }
            }
            p.frame(self);
        }
    }

    pub fn touch_frame(&mut self) {
        if let Some(t) = self.seat.get_touch() {
            t.frame(self);
        }
    }

    pub fn clear(&mut self, window: Option<&mut crate::Window>) {
        self.ime.focus(None);
        self.pointer_id = None;
        if let Some(FrameBuffer::Dmabuf { buffer, .. }) = self.frame.take() {
            buffer.release();
        }
        self.pending.clear();
        self.evicted.clear();
        self.dirty = true;
        if let Some(win) = window {
            win.clear_dmabuf_cache();
            if win.draw_none() {
                self.dirty = false;
            }
        }
    }

    pub fn tick(&mut self, window: Option<&mut crate::Window>) {
        if self.ime.surface.as_ref().is_some_and(|s| !s.is_alive()) {
            self.ime.focus(None);
        }
        if self.frame.as_ref().is_some_and(|f| !f.surface().is_alive()) {
            if let Some(FrameBuffer::Dmabuf { buffer, .. }) = self.frame.take() {
                buffer.release();
            }
            self.dirty = true;
        }
        // Keep callbacks queued across Surface loss or a failed post.
        let Some(win) = window else { return };
        for key in self.evicted.drain(..) {
            win.evict_dmabuf(key);
        }
        if self.dirty {
            let ok = match self.frame.as_ref() {
                Some(FrameBuffer::Shm { width, pixels, .. }) => win.draw_shm(*width, pixels),
                Some(FrameBuffer::Dmabuf { buffer, dmabuf, .. }) => {
                    win.draw_dmabuf(buf_key(buffer), dmabuf)
                }
                None => win.draw_none(),
            };
            if !ok {
                return;
            }
            self.dirty = false;
            if let Some(FrameBuffer::Dmabuf { buffer, .. }) = self.frame.as_ref() {
                buffer.release();
            }
        }
        let time = self.start.elapsed().as_millis() as u32;
        for surface in self.pending.drain(..).filter(|s| s.is_alive()) {
            with_states(&surface, |states| {
                let mut cache = states.cached_state.get::<SurfaceAttributes>();
                for callback in cache.current().frame_callbacks.drain(..) {
                    callback.done(time);
                }
            });
        }
    }
}

impl DmabufHandler for App {
    fn dmabuf_state(&mut self) -> &mut DmabufState { &mut self.dma }
    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        use smithay::backend::allocator::Buffer as _;
        let fmt = dmabuf.format();
        if matches!(
            fmt.code,
            Fourcc::Argb8888 | Fourcc::Xrgb8888 | Fourcc::Abgr8888 | Fourcc::Xbgr8888
        ) {
            let _ = notifier.successful::<Self>();
        } else {
            log::warn!("dmabuf rejected unsupported format: {:?}", fmt.code);
            notifier.failed();
        }
    }
}
delegate_dmabuf!(App);

#[derive(Default)]
pub struct ClientState { compositor_state: CompositorClientState }
impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}
delegate_xdg_shell!(App);
delegate_compositor!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_data_device!(App);

use wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3::{self as manager, ZwpTextInputManagerV3},
    zwp_text_input_v3::{self as input, ZwpTextInputV3},
};
use wayland_server::{DataInit, Dispatch, DisplayHandle};

impl wayland_server::GlobalDispatch<ZwpTextInputManagerV3, ()> for App {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client,
        resource: wayland_server::New<ZwpTextInputManagerV3>, _: &(), init: &mut DataInit<'_, Self>) {
        init.init(resource, ());
    }
}

#[derive(Default)]
struct Editor {
    serial: u32,
    enabled: bool,
    pending: Option<bool>,
    rect: Option<[i32;4]>,
    pending_rect: Option<[i32;4]>,
}

#[derive(Default)]
pub struct Ime {
    surface: Option<WlSurface>,
    inputs: Vec<ZwpTextInputV3>,
    active: Option<ZwpTextInputV3>,
    pub changed: Option<bool>,
}

impl Ime {
    fn focus(&mut self, surface: Option<WlSurface>) {
        if self.surface == surface { return; }
        if let Some(old) = self.surface.take() {
            for input in &self.inputs {
                if old.is_alive() && input.id().same_client_as(&old.id()) { input.leave(&old); }
                let mut editor = input.data::<std::sync::Mutex<Editor>>().unwrap().lock().unwrap();
                *editor = Editor { serial: editor.serial, ..Default::default() };
            }
            if self.active.take().is_some() { self.changed = Some(false); }
        }
        if let Some(new) = &surface {
            for input in &self.inputs {
                if input.id().same_client_as(&new.id()) { input.enter(new); }
            }
        }
        self.surface = surface;
    }

    pub fn deliver(&self, event: crate::Edit) {
        let Some(input) = &self.active else { return };
        if !input.is_alive() || !self.surface.as_ref().is_some_and(Resource::is_alive) { return; }
        let serial = input.data::<std::sync::Mutex<Editor>>().unwrap().lock().unwrap().serial;
        match event {
            crate::Edit::Commit(text) => {
                input.commit_string(Some(text));
            }
            crate::Edit::Preedit(text,begin,end) => input.preedit_string(Some(text),begin,end),
            crate::Edit::Delete(before,after) => input.delete_surrounding_text(before,after),
        }
        input.done(serial);
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for App {
    fn request(app: &mut Self, _: &Client, _: &ZwpTextInputManagerV3, req: manager::Request,
        _: &(), _: &DisplayHandle, init: &mut DataInit<'_,Self>) {
        if let manager::Request::GetTextInput { id, seat } = req {
            if Seat::<Self>::from_resource(&seat).as_ref() != Some(&app.seat) { return; }
            let input = init.init(id, std::sync::Mutex::new(Editor::default()));
            if let Some(surface) = &app.ime.surface {
                if input.id().same_client_as(&surface.id()) { input.enter(surface); }
            }
            app.ime.inputs.push(input);
        }
    }
}

// Native Android IMEs have no Wayland input-method resource. Track the v3
// double-buffered requests directly and count commits per text-input object.
impl Dispatch<ZwpTextInputV3, std::sync::Mutex<Editor>> for App {
    fn request(app: &mut Self, _: &Client, input: &ZwpTextInputV3, req: input::Request,
        data: &std::sync::Mutex<Editor>, _: &DisplayHandle, _: &mut DataInit<'_,Self>) {
        let mut editor = data.lock().unwrap();
        if matches!(req,input::Request::Commit) { editor.serial = editor.serial.wrapping_add(1); }
        if !app.ime.surface.as_ref().is_some_and(|s| s.is_alive() && input.id().same_client_as(&s.id())) { return; }
        match req {
            input::Request::Enable | input::Request::Disable => {
                editor.pending = Some(matches!(req,input::Request::Enable));
                editor.pending_rect = None;
            }
            input::Request::SetCursorRectangle{x,y,width,height} => editor.pending_rect=Some([x,y,width,height]),
            input::Request::Commit => {
                if let Some(enabled) = editor.pending.take() {
                    editor.enabled = enabled;
                    editor.rect = None;
                    if enabled {
                        app.ime.active=Some(input.clone());
                        app.ime.changed=Some(true);
                    } else if app.ime.active.as_ref()==Some(input) {
                        app.ime.active=None;
                        app.ime.changed=Some(false);
                    }
                }
                if let Some(rect) = editor.pending_rect.take() { editor.rect=Some(rect); }
            }
            _ => {}
        }
    }
    fn destroyed(app:&mut Self, _:wayland_server::backend::ClientId, input:&ZwpTextInputV3, _: &std::sync::Mutex<Editor>) {
        app.ime.inputs.retain(|i| i!=input);
        if app.ime.active.as_ref()==Some(input) {
            app.ime.active=None;
            app.ime.changed=Some(false);
        }
    }
}
