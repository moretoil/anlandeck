//! One S16LE stereo producer. All socket and AAudio work stays off the display thread.
use jni::{objects::JObject, JNIEnv};
use std::{
    ffi::c_void,
    fs,
    io::{self, Read},
    os::unix::{
        fs::FileTypeExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

const RATE: i32 = 48000;
const FRAME: usize = 4;
const BLOCK: usize = 240;
const DISCONNECTED: i32 = 13;
const ERROR_DISCONNECTED: i32 = -899;
static FOREGROUND: AtomicBool = AtomicBool::new(false);

#[no_mangle]
pub extern "system" fn Java_dev_mvp_CompositorBridge_audioForeground(
    _: JNIEnv,
    _: JObject,
    active: u8,
) {
    FOREGROUND.store(active != 0, Ordering::Release);
}

type Handle = *mut c_void;
#[link(name = "aaudio")]
extern "C" {
    fn AAudio_createStreamBuilder(out: *mut Handle) -> i32;
    fn AAudioStreamBuilder_delete(builder: Handle) -> i32;
    fn AAudioStreamBuilder_setDirection(builder: Handle, direction: i32);
    fn AAudioStreamBuilder_setPerformanceMode(builder: Handle, mode: i32);
    fn AAudioStreamBuilder_setFormat(builder: Handle, format: i32);
    fn AAudioStreamBuilder_setChannelCount(builder: Handle, channels: i32);
    fn AAudioStreamBuilder_setSampleRate(builder: Handle, rate: i32);
    fn AAudioStreamBuilder_openStream(builder: Handle, out: *mut Handle) -> i32;
    fn AAudioStream_getFramesPerBurst(stream: Handle) -> i32;
    fn AAudioStream_getXRunCount(stream: Handle) -> i32;
    fn AAudioStream_getState(stream: Handle) -> i32;
    fn AAudioStream_getFramesRead(stream: Handle) -> i64;
    fn AAudioStream_getFramesWritten(stream: Handle) -> i64;
    fn AAudioStream_requestStart(stream: Handle) -> i32;
    fn AAudioStream_requestPause(stream: Handle) -> i32;
    fn AAudioStream_write(stream: Handle, data: *const c_void, frames: i32, timeout_ns: i64)
        -> i32;
    fn AAudioStream_close(stream: Handle) -> i32;
}

fn check(result: i32) -> io::Result<()> {
    if result == ERROR_DISCONNECTED {
        Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "AAudio disconnected",
        ))
    } else if result < 0 {
        Err(io::Error::other(format!("AAudio status {result}")))
    } else {
        Ok(())
    }
}

struct Output(Handle);
impl Drop for Output {
    fn drop(&mut self) {
        unsafe {
            AAudioStream_close(self.0);
        }
    }
}
impl Output {
    fn open() -> io::Result<Self> {
        unsafe {
            let mut builder = ptr::null_mut();
            check(AAudio_createStreamBuilder(&mut builder))?;
            AAudioStreamBuilder_setDirection(builder, 0); // OUTPUT
            AAudioStreamBuilder_setPerformanceMode(builder, 12); // LOW_LATENCY
            AAudioStreamBuilder_setFormat(builder, 1); // PCM_I16
            AAudioStreamBuilder_setChannelCount(builder, 2);
            AAudioStreamBuilder_setSampleRate(builder, RATE);
            let mut stream = ptr::null_mut();
            let result = AAudioStreamBuilder_openStream(builder, &mut stream);
            AAudioStreamBuilder_delete(builder);
            check(result)?;
            log::info!(
                "MvpAudio open 48000 Hz stereo i16 burst={}",
                AAudioStream_getFramesPerBurst(stream)
            );
            Ok(Self(stream))
        }
    }

    fn write(&self, bytes: &[u8], timeout: i64) -> io::Result<usize> {
        let frames = unsafe {
            AAudioStream_write(
                self.0,
                bytes.as_ptr().cast(),
                (bytes.len() / FRAME) as i32,
                timeout,
            )
        };
        check(frames)?;
        Ok(frames as usize * FRAME)
    }
}

// Keep partial frames across reads. Only advance the head for accepted frames.
#[derive(Default)]
struct Ring {
    data: Vec<u8>,
    head: usize,
    used: usize,
    eof: bool,
}
impl Ring {
    fn fill(&mut self, socket: &mut UnixStream) -> io::Result<()> {
        let cap = self.data.len();
        while !self.eof && self.used < cap {
            let tail = (self.head + self.used) % cap;
            let end = (tail + cap - self.used).min(cap);
            match socket.read(&mut self.data[tail..end]) {
                Ok(0) => self.eof = true,
                Ok(n) => self.used += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn block(&self) -> &[u8] {
        let len = self
            .used
            .min(self.data.len() - self.head)
            .min(BLOCK * FRAME);
        &self.data[self.head..self.head + len / FRAME * FRAME]
    }

    fn consume(&mut self, bytes: usize) {
        self.head = (self.head + bytes) % self.data.len();
        self.used -= bytes;
    }
}

fn play(mut socket: UnixStream, stop: &AtomicBool) -> io::Result<()> {
    socket.set_nonblocking(true)?;
    let mut ring = Ring {
        data: vec![0; BLOCK * FRAME * 12],
        ..Default::default()
    };
    let mut output: Option<Output> = None;
    let mut running = false;
    let mut total = 0;
    let mut last_data = Instant::now();
    let mut end_frame = 0;
    let mut retries = 0;
    let silence = [0u8; BLOCK * FRAME];
    // A route change can race a successful state query. Retry failed writes
    // without consuming the unaccepted part of the ring.
    macro_rules! device {
        ($operation:expr, $cycle:lifetime) => {
            match $operation {
                Ok(value) => value,
                Err(e) if e.kind()==io::ErrorKind::NotConnected && retries<3 => {
                    output=None;
                    running=false;
                    retries+=1;
                    thread::sleep(Duration::from_millis(50));
                    continue $cycle;
                }
                Err(e) => return Err(e),
            }
        };
    }
    'cycle: while !stop.load(Ordering::Acquire) {
        ring.fill(&mut socket)?;
        if ring.eof && ring.used < FRAME && output.is_none() {
            break;
        }
        if !FOREGROUND.load(Ordering::Acquire) {
            if running {
                let stream: &Output = output.as_ref().unwrap();
                device!(check(unsafe { AAudioStream_requestPause(stream.0) }), 'cycle);
                log::info!("MvpAudio paused frames={total}");
                running = false;
            }
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        if output.is_none() {
            if !ring.eof
                && (ring.used < FRAME
                    || (ring.used < BLOCK * FRAME * 3
                        && last_data.elapsed() < Duration::from_millis(15)))
            {
                thread::sleep(Duration::from_millis(2));
                continue;
            }
            output = Some(device!(Output::open(), 'cycle));
        }
        let stream = output.as_ref().unwrap();
        if unsafe { AAudioStream_getState(stream.0) } == DISCONNECTED {
            device!(check(ERROR_DISCONNECTED), 'cycle);
        }
        if !running {
            // Prime before start, including on resume. A full paused queue is fine.
            while !ring.block().is_empty() {
                let n = device!(stream.write(ring.block(), 0), 'cycle);
                if n == 0 {
                    break;
                }
                ring.consume(n);
                total += n / FRAME;
            }
            end_frame = unsafe { AAudioStream_getFramesWritten(stream.0) };
            device!(check(unsafe { AAudioStream_requestStart(stream.0) }), 'cycle);
            log::info!("MvpAudio started");
            running = true;
            last_data = Instant::now();
        }
        let empty = ring.block().is_empty();
        if empty
            && (ring.eof || last_data.elapsed() > Duration::from_millis(150))
            && unsafe { AAudioStream_getFramesRead(stream.0) } >= end_frame
        {
            log::info!("MvpAudio drained pcm_frames={total} read={} end={end_frame} xruns={} trailing_bytes={}",
                unsafe { AAudioStream_getFramesRead(stream.0) },unsafe { AAudioStream_getXRunCount(stream.0) },ring.used);
            if ring.eof {
                break;
            }
            output = None;
            running = false;
            continue;
        }
        let bytes = if empty { &silence[..] } else { ring.block() };
        let n = device!(stream.write(bytes, 20_000_000), 'cycle);
        if n == 0 {
            thread::sleep(Duration::from_millis(1));
        } else if !empty {
            ring.consume(n);
            total += n / FRAME;
            end_frame = unsafe { AAudioStream_getFramesWritten(stream.0) };
            last_data = Instant::now();
        }
    }
    Ok(())
}

pub struct Bridge(Arc<AtomicBool>);
impl Drop for Bridge {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
impl Bridge {
    pub fn spawn(path: PathBuf) -> Self {
        let flag = Arc::new(AtomicBool::new(false));
        let stop = flag.clone();
        thread::spawn(move || {
            let serve = || -> io::Result<()> {
                if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket()) {
                    fs::remove_file(&path)?;
                }
                let listener = UnixListener::bind(&path)?;
                listener.set_nonblocking(true)?;
                log::info!("MvpAudio listening {}", path.display());
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((socket, _)) => {
                            if let Err(e) = play(socket, &stop) {
                                log::warn!("MvpAudio client: {e}");
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10))
                        }
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            };
            if let Err(e) = serve() {
                log::error!("MvpAudio: {e}");
            }
        });
        Self(flag)
    }
}
