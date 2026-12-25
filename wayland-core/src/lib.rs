mod state;
mod audio;
mod render;
mod vk_render;

use calloop::{EventLoop, channel::{self, Event, Sender}};
use jni::{JNIEnv, objects::{JObject, JString}};
use state::{App, ClientState};
use std::{ffi::c_void, sync::{Arc, Mutex}, time::Duration};
use wayland_server::{Display, ListeningSocket};

#[repr(C)]
#[derive(Default)]
struct Buffer {
    width: i32,
    height: i32,
    stride: i32,
    format: i32,
    bits: *mut u32,
    reserved: [u32; 6],
}

#[link(name = "android")]
extern "C" {
    fn ANativeWindow_fromSurface(env: *mut jni::sys::JNIEnv, surface: jni::sys::jobject) -> *mut c_void;
    fn ANativeWindow_release(window: *mut c_void);
    fn ANativeWindow_setBuffersGeometry(window: *mut c_void, w: i32, h: i32, format: i32) -> i32;
    fn ANativeWindow_lock(window: *mut c_void, buffer: *mut Buffer, dirty: *mut c_void) -> i32;
    fn ANativeWindow_unlockAndPost(window: *mut c_void) -> i32;
}

pub struct Window {
    ptr: *mut c_void,
    gl: Option<render::GlRenderer>,
    vk: Option<vk_render::TurnipBridge>,
    vk_tried: bool,
    vw: i32,
    vh: i32,
}
// The channel transfers the acquired reference to one render thread.
unsafe impl Send for Window {}
impl Drop for Window {
    fn drop(&mut self) {
        // Destroy Vulkan/EGL resources before releasing ANativeWindow.
        self.vk = None;
        self.gl = None;
        unsafe { ANativeWindow_release(self.ptr) }
    }
}

impl Window {
    fn init_gl(&mut self, vw: i32, vh: i32) {
        self.vw = vw;
        self.vh = vh;
        if self.gl.is_none() {
            self.gl = render::GlRenderer::new(self.ptr);
            if let Some(gl) = &self.gl {
                log::info!("MvpGl backend active (dmabuf_import={})", gl.can_import_dmabuf());
            } else {
                log::warn!("MvpGl unavailable, falling back to CPU ANativeWindow_lock");
            }
        }
    }

    pub fn draw_none(&mut self) -> bool {
        if let Some(gl) = &mut self.gl {
            if gl.clear(self.vw, self.vh) {
                return true;
            }
        }
        self.draw_cpu(None)
    }

    pub fn draw_shm(&mut self, width: usize, pixels: &[u32]) -> bool {
        if let Some(gl) = &mut self.gl {
            if gl.draw_shm(self.vw, self.vh, width, pixels) {
                return true;
            }
        }
        self.draw_cpu(Some((width, pixels)))
    }

    pub fn evict_dmabuf(&mut self, key: u64) {
        if let Some(vk) = &mut self.vk {
            vk.evict(key);
        }
    }

    pub fn clear_dmabuf_cache(&mut self) {
        if let Some(gl) = &mut self.gl {
            gl.clear_ahb_cache();
        }
        if let Some(vk) = &mut self.vk {
            vk.clear_cache();
        }
    }

    pub fn draw_dmabuf(&mut self, key: u64, dmabuf: &smithay::backend::allocator::dmabuf::Dmabuf) -> bool {
        if let Some(gl) = &mut self.gl {
            if gl.can_import_dmabuf() && gl.draw_dmabuf(self.vw, self.vh, dmabuf) {
                return true;
            }
        }
        if !self.vk_tried {
            self.vk_tried = true;
            self.vk = vk_render::TurnipBridge::open();
        }
        if let (Some(vk), Some(gl)) = (&mut self.vk, &mut self.gl) {
            if let Some((ahb, swap_rb)) = vk.copy_dmabuf_to_ahb(key, dmabuf) {
                return gl.draw_ahb(self.vw, self.vh, ahb, swap_rb);
            }
        }
        false
    }

    fn draw_cpu(&self, frame: Option<(usize, &[u32])>) -> bool {
        let mut b = Buffer::default();
        unsafe {
            if ANativeWindow_lock(self.ptr, &mut b, std::ptr::null_mut()) != 0 {
                return false;
            }
            let valid = b.width > 0 && b.height > 0 && b.stride >= b.width
                && !b.bits.is_null() && matches!(b.format, 1 | 2);
            let mut buf_swapped = Vec::new();
            let swizzled = frame.map(|(w, pixels)| {
                buf_swapped.reserve(pixels.len());
                for &p in pixels {
                    buf_swapped.push(p.swap_bytes().rotate_right(8) | 0xff000000);
                }
                (w, buf_swapped.as_slice())
            });
            if valid {
                let (w,h) = (b.width as usize, b.height as usize);
                let mut previous = None;
                for y in 0..h {
                    let row = std::slice::from_raw_parts_mut(b.bits.add(y*b.stride as usize), w);
                    if let Some((width, pixels)) = swizzled {
                        let base = (y * (pixels.len()/width) / h) * width;
                        if previous == Some(base) {
                            std::ptr::copy_nonoverlapping(b.bits.add((y-1)*b.stride as usize),row.as_mut_ptr(),w);
                            continue;
                        }
                        previous = Some(base);
                        if width == w {
                            row.copy_from_slice(&pixels[base..base+w]);
                            continue;
                        }
                        for (x, dst) in row.iter_mut().enumerate() {
                            *dst = pixels[base + x*width/w];
                        }
                    } else {
                        row.fill(0xff000000);
                    }
                }
            }
            ANativeWindow_unlockAndPost(self.ptr) == 0 && valid
        }
    }
}

enum Edit {
    Commit(String),
    Preedit(String,i32,i32),
    Delete(u32,u32),
}
enum Command {
    Ime(Edit),
    Surface(Option<Window>, i32, i32),
    Touch(i32,i32,f32,f32),
    TouchFrame,
    Key(u32,bool),
    Clear,
    Vsync,
    Stop,
}
static TX: Mutex<Option<Sender<Command>>> = Mutex::new(None);

struct Server {
    app: App,
    window: Option<Window>,
    running: bool,
    vsync: bool,
}

fn run(path: String, rx: channel::Channel<Command>, vm:jni::JavaVM, bridge:jni::objects::GlobalRef) -> Result<(), Box<dyn std::error::Error>> {
    let _audio = audio::Bridge::spawn(std::path::Path::new(&path).join("audio.sock"));
    let mut env = vm.attach_current_thread()?;
    let listener = ListeningSocket::bind_absolute(std::path::PathBuf::from(path).join("wayland-0"))?;
    let mut display = Display::<App>::new()?;
    let mut server = Server { app: App::new(&display), window: None, running: true, vsync: false };
    let mut events = EventLoop::<Server>::try_new()?;
    events.handle().insert_source(rx, |event, _, server| match event {
        Event::Msg(Command::Surface(window,w,h)) => {
            server.window = window;
            if let Some(win) = &mut server.window {
                unsafe { ANativeWindow_setBuffersGeometry(win.ptr, 0, 0, 1); }
                win.init_gl(w, h);
                server.app.resize((w,h));
            }
        }
        Event::Msg(Command::Touch(a,id,x,y)) => server.app.touch(a,id,x,y),
        Event::Msg(Command::TouchFrame) => server.app.touch_frame(),
        Event::Msg(Command::Key(code,down)) => server.app.key(code,down),
        Event::Msg(Command::Ime(edit)) => server.app.ime.deliver(edit),
        Event::Msg(Command::Clear) => server.app.clear(server.window.as_mut()),
        Event::Msg(Command::Vsync) => server.vsync=true,
        _ => server.running = false,
    }).map_err(|err| err.error)?;
    log::info!("listening on wayland-0, ABI {}", std::env::consts::ARCH);
    while server.running {
        events.dispatch(Duration::from_millis(4), &mut server)?;
        while let Some(stream) = listener.accept()? {
            display.handle().insert_client(stream, Arc::new(ClientState::default()))?;
        }
        display.dispatch_clients(&mut server.app)?;
        if std::mem::take(&mut server.vsync) {
            server.app.tick(server.window.as_mut());
        }
        if let Some(enabled) = server.app.ime.changed.take() {
            env.call_method(&bridge,"onImeEnabled","(Z)V",&[jni::objects::JValue::Bool(enabled as u8)])?;
        }
        display.flush_clients()?;
    }
    Ok(())
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_start(
    mut env: JNIEnv, obj: JObject, dir: JString,
) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info));
    let Ok(path) = env.get_string(&dir) else { return };
    let mut slot = TX.lock().unwrap();
    if slot.is_some() { return; }
    let (tx, rx) = channel::channel();
    *slot = Some(tx);
    let path = String::from(path);
    let vm = env.get_java_vm().unwrap();
    let bridge = env.new_global_ref(obj).unwrap();
    std::thread::spawn(move || {
        if let Err(err) = run(path, rx, vm, bridge) { log::error!("Wayland: {err}"); }
        *TX.lock().unwrap() = None;
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_surface(
    env: JNIEnv, _: JObject, surface: JObject, w: i32, h: i32,
) {
    if let Some(tx) = TX.lock().unwrap().as_ref() {
        let window = if surface.is_null() { None } else {
            let ptr = unsafe { ANativeWindow_fromSurface(env.get_raw(), surface.as_raw()) };
            if ptr.is_null() { return; }
            Some(Window { ptr, gl: None, vk: None, vk_tried: false, vw: w, vh: h })
        };
        let _ = tx.send(Command::Surface(window,w,h));
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_stop(_: JNIEnv, _: JObject) {
    if let Some(tx) = TX.lock().unwrap().as_ref() {
        let _ = tx.send(Command::Stop);
    }
}

fn send(command: Command) {
    if let Some(tx) = TX.lock().unwrap().as_ref() { let _ = tx.send(command); }
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_nativeOnTouch(
    _: JNIEnv, _: JObject, action:i32, id:i32, x:f32, y:f32,
) { send(Command::Touch(action,id,x,y)); }

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_nativeOnTouchFrame(
    _: JNIEnv, _: JObject,
) { send(Command::TouchFrame); }

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_nativeOnKey(
    _: JNIEnv, _: JObject, key:i32, down:u8,
) {
    let code = match key {
        29..=54 => [30,48,46,32,18,33,34,35,23,36,37,38,50,49,24,25,16,19,31,20,22,47,17,45,21,44][(key-29) as usize],
        7 => 11, 8..=16 => (key-6) as u32,
        19 => 103, 20 => 108, 21 => 105, 22 => 106,
        66 | 23 => 28, 67 => 14, 112 => 111, 62 => 57, 61 => 15, 111 => 1,
        59 => 42, 60 => 54, 113 => 29, 114 => 97,
        _ => return,
    };
    send(Command::Key(code,down!=0));
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_vsync(_:JNIEnv,_:JObject) {
    send(Command::Vsync);
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_clearFrame(_:JNIEnv,_:JObject) {
    send(Command::Clear);
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_nativeOnCommitText(mut env:JNIEnv,_:JObject,text:JString) {
    let Ok(value) = env.get_string(&text) else { return };
    let text = String::from(value).replace('\0',"");
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut end = rest.len().min(4000);
        while !rest.is_char_boundary(end) { end-=1; }
        send(Command::Ime(Edit::Commit(rest[..end].into())));
        rest=&rest[end..];
    }
    if text.is_empty() { send(Command::Ime(Edit::Commit(text))); }
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_nativeOnPreedit(mut env:JNIEnv,_:JObject,text:JString,begin:i32,end:i32) {
    let Ok(value) = env.get_string(&text) else { return };
    let mut text = String::from(value).replace('\0',"");
    while text.len()>4000 { text.pop(); }
    let limit=text.len() as i32;
    send(Command::Ime(Edit::Preedit(text,begin.clamp(-1,limit),end.clamp(-1,limit))));
}

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_nativeOnDeleteSurrounding(_:JNIEnv,_:JObject,before:i32,after:i32) {
    send(Command::Ime(Edit::Delete(before.max(0) as u32,after.max(0) as u32)));
}
