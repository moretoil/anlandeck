//! Minimal EGL/GLES3 presenter for `wl_shm` (texture upload + GPU swizzle/scale)
//! and `zwp_linux_dmabuf_v1` (zero-copy `EGL_LINUX_DMA_BUF_EXT` import).
use smithay::backend::allocator::{dmabuf::Dmabuf, Buffer as _, Fourcc};
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    os::unix::io::AsRawFd,
    ptr,
};

type EglDisplay = *mut c_void;
type EglContext = *mut c_void;
type EglSurface = *mut c_void;
type EglConfig = *mut c_void;
type EglImage = *mut c_void;
type EglBoolean = u32;
type EglInt = i32;
type GLuint = u32;
type GLint = i32;
type GLenum = u32;
type GLsizei = i32;

const EGL_DEFAULT_DISPLAY: *mut c_void = ptr::null_mut();
const EGL_NO_DISPLAY: EglDisplay = ptr::null_mut();
const EGL_NO_CONTEXT: EglContext = ptr::null_mut();
const EGL_NO_SURFACE: EglSurface = ptr::null_mut();
const EGL_NO_IMAGE: EglImage = ptr::null_mut();
const EGL_TRUE: EglBoolean = 1;
const EGL_NONE: EglInt = 0x3038;
const EGL_SURFACE_TYPE: EglInt = 0x3033;
const EGL_WINDOW_BIT: EglInt = 0x0004;
const EGL_RENDERABLE_TYPE: EglInt = 0x3040;
const EGL_OPENGL_ES2_BIT: EglInt = 0x0004;
const EGL_OPENGL_ES3_BIT: EglInt = 0x0040;
const EGL_RED_SIZE: EglInt = 0x3024;
const EGL_GREEN_SIZE: EglInt = 0x3023;
const EGL_BLUE_SIZE: EglInt = 0x3022;
const EGL_ALPHA_SIZE: EglInt = 0x3021;
const EGL_CONTEXT_CLIENT_VERSION: EglInt = 0x3098;
const EGL_VENDOR: EglInt = 0x3053;
const EGL_VERSION: EglInt = 0x3054;
const EGL_EXTENSIONS: EglInt = 0x3055;
const EGL_WIDTH: EglInt = 0x3057;
const EGL_HEIGHT: EglInt = 0x3056;

const EGL_LINUX_DMA_BUF_EXT: GLenum = 0x3270;
const EGL_NATIVE_BUFFER_ANDROID: GLenum = 0x3140;
const EGL_LINUX_DRM_FOURCC_EXT: isize = 0x3271;
const EGL_DMA_BUF_PLANE0_FD_EXT: isize = 0x3272;
const EGL_DMA_BUF_PLANE0_OFFSET_EXT: isize = 0x3273;
const EGL_DMA_BUF_PLANE0_PITCH_EXT: isize = 0x3274;
const EGL_DMA_BUF_PLANE1_FD_EXT: isize = 0x3275;
const EGL_DMA_BUF_PLANE1_OFFSET_EXT: isize = 0x3276;
const EGL_DMA_BUF_PLANE1_PITCH_EXT: isize = 0x3277;
const EGL_DMA_BUF_PLANE2_FD_EXT: isize = 0x3278;
const EGL_DMA_BUF_PLANE2_OFFSET_EXT: isize = 0x3279;
const EGL_DMA_BUF_PLANE2_PITCH_EXT: isize = 0x327A;
const EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT: isize = 0x3443;
const EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT: isize = 0x3444;
const EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT: isize = 0x3445;
const EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT: isize = 0x3446;
const EGL_DMA_BUF_PLANE2_MODIFIER_LO_EXT: isize = 0x3447;
const EGL_DMA_BUF_PLANE2_MODIFIER_HI_EXT: isize = 0x3448;

const GL_TEXTURE_2D: GLenum = 0x0DE1;
const GL_TEXTURE0: GLenum = 0x84C0;
const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
const GL_LINEAR: GLint = 0x2601;
const GL_CLAMP_TO_EDGE: GLint = 0x812F;
const GL_RGBA: GLenum = 0x1908;
const GL_UNSIGNED_BYTE: GLenum = 0x1401;
const GL_COLOR_BUFFER_BIT: GLenum = 0x4000;
const GL_VERTEX_SHADER: GLenum = 0x8B31;
const GL_FRAGMENT_SHADER: GLenum = 0x8B30;
const GL_COMPILE_STATUS: GLenum = 0x8B81;
const GL_LINK_STATUS: GLenum = 0x8B82;
const GL_TRIANGLES: GLenum = 0x0004;
const GL_FLOAT: GLenum = 0x1406;
const GL_UNPACK_ALIGNMENT: GLenum = 0x0CF5;
const GL_RENDERER: GLenum = 0x1F01;
const GL_VERSION: GLenum = 0x1F02;

#[link(name = "EGL")]
extern "C" {
    fn eglGetDisplay(display_id: *mut c_void) -> EglDisplay;
    fn eglInitialize(dpy: EglDisplay, major: *mut EglInt, minor: *mut EglInt) -> EglBoolean;
    fn eglChooseConfig(
        dpy: EglDisplay,
        attrib_list: *const EglInt,
        configs: *mut EglConfig,
        config_size: EglInt,
        num_config: *mut EglInt,
    ) -> EglBoolean;
    fn eglCreateContext(
        dpy: EglDisplay,
        config: EglConfig,
        share_context: EglContext,
        attrib_list: *const EglInt,
    ) -> EglContext;
    fn eglCreateWindowSurface(
        dpy: EglDisplay,
        config: EglConfig,
        win: *mut c_void,
        attrib_list: *const EglInt,
    ) -> EglSurface;
    fn eglDestroySurface(dpy: EglDisplay, surface: EglSurface) -> EglBoolean;
    fn eglDestroyContext(dpy: EglDisplay, ctx: EglContext) -> EglBoolean;
    fn eglTerminate(dpy: EglDisplay) -> EglBoolean;
    fn eglMakeCurrent(
        dpy: EglDisplay,
        draw: EglSurface,
        read: EglSurface,
        ctx: EglContext,
    ) -> EglBoolean;
    fn eglSwapBuffers(dpy: EglDisplay, surface: EglSurface) -> EglBoolean;
    fn eglSwapInterval(dpy: EglDisplay, interval: EglInt) -> EglBoolean;
    fn eglQueryString(dpy: EglDisplay, name: EglInt) -> *const c_char;
    fn eglGetProcAddress(procname: *const c_char) -> *const c_void;
    fn eglGetError() -> EglInt;
}

#[link(name = "GLESv2")]
extern "C" {
    fn glViewport(x: GLint, y: GLint, width: GLsizei, height: GLsizei);
    fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    fn glClear(mask: GLenum);
    fn glGenTextures(n: GLsizei, textures: *mut GLuint);
    fn glDeleteTextures(n: GLsizei, textures: *const GLuint);
    fn glActiveTexture(texture: GLenum);
    fn glBindTexture(target: GLenum, texture: GLuint);
    fn glTexParameteri(target: GLenum, pname: GLenum, param: GLint);
    fn glPixelStorei(pname: GLenum, param: GLint);
    fn glTexImage2D(
        target: GLenum,
        level: GLint,
        internalformat: GLint,
        width: GLsizei,
        height: GLsizei,
        border: GLint,
        format: GLenum,
        kind: GLenum,
        pixels: *const c_void,
    );
    fn glTexSubImage2D(
        target: GLenum,
        level: GLint,
        xoffset: GLint,
        yoffset: GLint,
        width: GLsizei,
        height: GLsizei,
        format: GLenum,
        kind: GLenum,
        pixels: *const c_void,
    );
    fn glCreateShader(kind: GLenum) -> GLuint;
    fn glShaderSource(
        shader: GLuint,
        count: GLsizei,
        string: *const *const c_char,
        length: *const GLint,
    );
    fn glCompileShader(shader: GLuint);
    fn glGetShaderiv(shader: GLuint, pname: GLenum, params: *mut GLint);
    fn glGetShaderInfoLog(
        shader: GLuint,
        buf_size: GLsizei,
        length: *mut GLsizei,
        info_log: *mut c_char,
    );
    fn glDeleteShader(shader: GLuint);
    fn glCreateProgram() -> GLuint;
    fn glAttachShader(program: GLuint, shader: GLuint);
    fn glLinkProgram(program: GLuint);
    fn glGetProgramiv(program: GLuint, pname: GLenum, params: *mut GLint);
    fn glDeleteProgram(program: GLuint);
    fn glUseProgram(program: GLuint);
    fn glGetAttribLocation(program: GLuint, name: *const c_char) -> GLint;
    fn glGetUniformLocation(program: GLuint, name: *const c_char) -> GLint;
    fn glUniform1i(location: GLint, v0: GLint);
    fn glEnableVertexAttribArray(index: GLuint);
    fn glVertexAttribPointer(
        index: GLuint,
        size: GLint,
        kind: GLenum,
        normalized: u8,
        stride: GLsizei,
        pointer: *const c_void,
    );
    fn glDrawArrays(mode: GLenum, first: GLint, count: GLsizei);
    fn glGetString(name: GLenum) -> *const c_char;
}

type CreateImageFn =
    unsafe extern "C" fn(EglDisplay, EglContext, GLenum, *mut c_void, *const isize) -> EglImage;
type DestroyImageFn = unsafe extern "C" fn(EglDisplay, EglImage) -> EglBoolean;
type ImageTargetTexFn = unsafe extern "C" fn(GLenum, EglImage);
type GetNativeClientBufFn = unsafe extern "C" fn(*const c_void) -> *mut c_void;

const VERT: &str = r#"
attribute vec2 aPos;
varying vec2 vUv;
void main() {
    vUv = vec2(aPos.x * 0.5 + 0.5, 0.5 - aPos.y * 0.5);
    gl_Position = vec4(aPos, 0.0, 1.0);
}
"#;

const FRAG: &str = r#"
precision mediump float;
varying vec2 vUv;
uniform sampler2D uTex;
uniform int uSwapRb;
void main() {
    vec4 c = texture2D(uTex, vUv);
    if (uSwapRb != 0) {
        gl_FragColor = vec4(c.b, c.g, c.r, 1.0);
    } else {
        gl_FragColor = vec4(c.r, c.g, c.b, 1.0);
    }
}
"#;

const QUAD: [f32; 12] = [
    -1.0, -1.0, 1.0, -1.0, -1.0, 1.0, //
    -1.0, 1.0, 1.0, -1.0, 1.0, 1.0,
];

unsafe fn cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    CStr::from_ptr(ptr).to_string_lossy().into_owned()
}

unsafe fn proc_addr<T>(name: &str) -> Option<T> {
    let c = CString::new(name).ok()?;
    let p = eglGetProcAddress(c.as_ptr());
    if p.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&p))
    }
}

unsafe fn compile(kind: GLenum, src: &str) -> Option<GLuint> {
    let shader = glCreateShader(kind);
    let c = CString::new(src).ok()?;
    let p = c.as_ptr();
    glShaderSource(shader, 1, &p, ptr::null());
    glCompileShader(shader);
    let mut ok = 0;
    glGetShaderiv(shader, GL_COMPILE_STATUS, &mut ok);
    if ok == 0 {
        let mut buf = [0u8; 512];
        let mut len = 0;
        glGetShaderInfoLog(shader, buf.len() as GLsizei, &mut len, buf.as_mut_ptr().cast());
        log::error!(
            "MvpGl shader compile failed: {}",
            String::from_utf8_lossy(&buf[..len as usize])
        );
        glDeleteShader(shader);
        return None;
    }
    Some(shader)
}

pub struct GlRenderer {
    display: EglDisplay,
    config: EglConfig,
    context: EglContext,
    surface: EglSurface,
    program: GLuint,
    pos_loc: GLuint,
    swap_loc: GLint,
    shm_tex: GLuint,
    shm_size: (usize, usize),
    dmabuf_tex: GLuint,
    dmabuf_image: EglImage,
    ahb_images: std::collections::HashMap<usize, EglImage>,
    create_image: Option<CreateImageFn>,
    destroy_image: Option<DestroyImageFn>,
    target_tex: Option<ImageTargetTexFn>,
    get_native_buf: Option<GetNativeClientBufFn>,
    pub dmabuf_import: bool,
    pub dmabuf_modifiers: bool,
    dmabuf_logged: bool,
    ahb_logged: bool,
}

impl Drop for GlRenderer {
    fn drop(&mut self) {
        unsafe {
            if let (Some(destroy), img) = (self.destroy_image, self.dmabuf_image) {
                if img != EGL_NO_IMAGE {
                    destroy(self.display, img);
                }
            }
            if let Some(destroy) = self.destroy_image {
                for (_, img) in self.ahb_images.drain() {
                    if img != EGL_NO_IMAGE {
                        destroy(self.display, img);
                    }
                }
            }
            if self.shm_tex != 0 {
                glDeleteTextures(1, &self.shm_tex);
            }
            if self.dmabuf_tex != 0 {
                glDeleteTextures(1, &self.dmabuf_tex);
            }
            if self.program != 0 {
                glDeleteProgram(self.program);
            }
            let _ = eglMakeCurrent(self.display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
            if self.surface != EGL_NO_SURFACE {
                eglDestroySurface(self.display, self.surface);
            }
            if self.context != EGL_NO_CONTEXT {
                eglDestroyContext(self.display, self.context);
            }
            if self.display != EGL_NO_DISPLAY {
                eglTerminate(self.display);
            }
        }
    }
}

impl GlRenderer {
    pub fn new(native_window: *mut c_void) -> Option<Self> {
        unsafe {
            let display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
            if display == EGL_NO_DISPLAY {
                log::warn!("MvpGl: eglGetDisplay failed");
                return None;
            }
            let (mut major, mut minor) = (0, 0);
            if eglInitialize(display, &mut major, &mut minor) != EGL_TRUE {
                log::warn!("MvpGl: eglInitialize failed err=0x{:x}", eglGetError());
                return None;
            }
            let exts = cstr(eglQueryString(display, EGL_EXTENSIONS));
            let dmabuf_import = exts.contains("EGL_EXT_image_dma_buf_import");
            let dmabuf_modifiers = exts.contains("EGL_EXT_image_dma_buf_import_modifiers");
            log::info!(
                "MvpGl: EGL {}.{} vendor={} dmabuf_import={} dmabuf_modifiers={}",
                major,
                minor,
                cstr(eglQueryString(display, EGL_VENDOR)),
                dmabuf_import,
                dmabuf_modifiers
            );

            let attribs_es3 = [
                EGL_SURFACE_TYPE,
                EGL_WINDOW_BIT,
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_ES3_BIT,
                EGL_RED_SIZE,
                8,
                EGL_GREEN_SIZE,
                8,
                EGL_BLUE_SIZE,
                8,
                EGL_ALPHA_SIZE,
                8,
                EGL_NONE,
            ];
            let attribs_es2 = [
                EGL_SURFACE_TYPE,
                EGL_WINDOW_BIT,
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_ES2_BIT,
                EGL_RED_SIZE,
                8,
                EGL_GREEN_SIZE,
                8,
                EGL_BLUE_SIZE,
                8,
                EGL_ALPHA_SIZE,
                8,
                EGL_NONE,
            ];
            let mut config = ptr::null_mut();
            let mut count = 0;
            let mut ctx_ver = 3;
            if eglChooseConfig(display, attribs_es3.as_ptr(), &mut config, 1, &mut count) != EGL_TRUE
                || count == 0
            {
                ctx_ver = 2;
                if eglChooseConfig(display, attribs_es2.as_ptr(), &mut config, 1, &mut count)
                    != EGL_TRUE
                    || count == 0
                {
                    log::warn!("MvpGl: eglChooseConfig failed");
                    eglTerminate(display);
                    return None;
                }
            }
            let ctx_attrs = [EGL_CONTEXT_CLIENT_VERSION, ctx_ver, EGL_NONE];
            let context = eglCreateContext(display, config, EGL_NO_CONTEXT, ctx_attrs.as_ptr());
            if context == EGL_NO_CONTEXT {
                log::warn!("MvpGl: eglCreateContext failed err=0x{:x}", eglGetError());
                eglTerminate(display);
                return None;
            }
            let surface = eglCreateWindowSurface(display, config, native_window, ptr::null());
            if surface == EGL_NO_SURFACE {
                log::warn!("MvpGl: eglCreateWindowSurface failed err=0x{:x}", eglGetError());
                eglDestroyContext(display, context);
                eglTerminate(display);
                return None;
            }
            if eglMakeCurrent(display, surface, surface, context) != EGL_TRUE {
                log::warn!("MvpGl: eglMakeCurrent failed err=0x{:x}", eglGetError());
                eglDestroySurface(display, surface);
                eglDestroyContext(display, context);
                eglTerminate(display);
                return None;
            }
            let _ = eglSwapInterval(display, 0);
            log::info!(
                "MvpGl: renderer={} version={}",
                cstr(glGetString(GL_RENDERER)),
                cstr(glGetString(GL_VERSION))
            );

            let vs = compile(GL_VERTEX_SHADER, VERT)?;
            let fs = compile(GL_FRAGMENT_SHADER, FRAG)?;
            let program = glCreateProgram();
            glAttachShader(program, vs);
            glAttachShader(program, fs);
            glLinkProgram(program);
            glDeleteShader(vs);
            glDeleteShader(fs);
            let mut linked = 0;
            glGetProgramiv(program, GL_LINK_STATUS, &mut linked);
            if linked == 0 {
                log::error!("MvpGl: shader link failed");
                glDeleteProgram(program);
                return None;
            }
            glUseProgram(program);
            let pos_name = CString::new("aPos").unwrap();
            let tex_name = CString::new("uTex").unwrap();
            let swap_name = CString::new("uSwapRb").unwrap();
            let pos_loc = glGetAttribLocation(program, pos_name.as_ptr());
            let tex_loc = glGetUniformLocation(program, tex_name.as_ptr());
            let swap_loc = glGetUniformLocation(program, swap_name.as_ptr());
            if pos_loc < 0 {
                glDeleteProgram(program);
                return None;
            }
            glUniform1i(tex_loc, 0);
            glActiveTexture(GL_TEXTURE0);
            glPixelStorei(GL_UNPACK_ALIGNMENT, 4);

            let mut shm_tex = 0;
            let mut dmabuf_tex = 0;
            glGenTextures(1, &mut shm_tex);
            glGenTextures(1, &mut dmabuf_tex);
            for tex in [shm_tex, dmabuf_tex] {
                glBindTexture(GL_TEXTURE_2D, tex);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            }

            let create_image: Option<CreateImageFn> = proc_addr("eglCreateImageKHR");
            let destroy_image: Option<DestroyImageFn> = proc_addr("eglDestroyImageKHR");
            let target_tex: Option<ImageTargetTexFn> = proc_addr("glEGLImageTargetTexture2DOES");
            let get_native_buf: Option<GetNativeClientBufFn> =
                proc_addr("eglGetNativeClientBufferANDROID");
            let can_dmabuf = dmabuf_import
                && create_image.is_some()
                && destroy_image.is_some()
                && target_tex.is_some();

            Some(Self {
                display,
                config,
                context,
                surface,
                program,
                pos_loc: pos_loc as GLuint,
                swap_loc,
                shm_tex,
                shm_size: (0, 0),
                dmabuf_tex,
                dmabuf_image: EGL_NO_IMAGE,
                ahb_images: std::collections::HashMap::new(),
                create_image,
                destroy_image,
                target_tex,
                get_native_buf,
                dmabuf_import: can_dmabuf,
                dmabuf_modifiers,
                dmabuf_logged: false,
                ahb_logged: false,
            })
        }
    }

    pub fn can_import_dmabuf(&self) -> bool {
        self.dmabuf_import
    }

    pub fn clear(&mut self, vw: i32, vh: i32) -> bool {
        unsafe {
            if eglMakeCurrent(self.display, self.surface, self.surface, self.context) != EGL_TRUE {
                return false;
            }
            glViewport(0, 0, vw.max(1), vh.max(1));
            glClearColor(0.0, 0.0, 0.0, 1.0);
            glClear(GL_COLOR_BUFFER_BIT);
            eglSwapBuffers(self.display, self.surface) == EGL_TRUE
        }
    }

    pub fn draw_shm(&mut self, vw: i32, vh: i32, width: usize, pixels: &[u32]) -> bool {
        if width == 0 || pixels.is_empty() {
            return self.clear(vw, vh);
        }
        let height = pixels.len() / width;
        unsafe {
            if eglMakeCurrent(self.display, self.surface, self.surface, self.context) != EGL_TRUE {
                return false;
            }
            glBindTexture(GL_TEXTURE_2D, self.shm_tex);
            if self.shm_size != (width, height) {
                glTexImage2D(
                    GL_TEXTURE_2D,
                    0,
                    GL_RGBA as GLint,
                    width as GLsizei,
                    height as GLsizei,
                    0,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    pixels.as_ptr().cast(),
                );
                self.shm_size = (width, height);
            } else {
                glTexSubImage2D(
                    GL_TEXTURE_2D,
                    0,
                    0,
                    0,
                    width as GLsizei,
                    height as GLsizei,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    pixels.as_ptr().cast(),
                );
            }
            self.draw_textured_quad(vw, vh, self.shm_tex, true)
        }
    }

    pub fn clear_ahb_cache(&mut self) {
        if let Some(destroy) = self.destroy_image {
            unsafe {
                for (_, img) in self.ahb_images.drain() {
                    if img != EGL_NO_IMAGE {
                        destroy(self.display, img);
                    }
                }
            }
        }
    }

    pub fn draw_ahb(&mut self, vw: i32, vh: i32, ahb: *mut c_void, swap_rb: bool) -> bool {
        let (Some(create_image), Some(target_tex), Some(get_native_buf)) = (
            self.create_image,
            self.target_tex,
            self.get_native_buf,
        ) else {
            return false;
        };
        unsafe {
            if eglMakeCurrent(self.display, self.surface, self.surface, self.context) != EGL_TRUE {
                return false;
            }
            let key = ahb as usize;
            let image = if let Some(&cached) = self.ahb_images.get(&key) {
                cached
            } else {
                let client_buf = get_native_buf(ahb);
                if client_buf.is_null() {
                    return false;
                }
                let attrs = [EGL_NONE as isize];
                let img = create_image(
                    self.display,
                    EGL_NO_CONTEXT,
                    EGL_NATIVE_BUFFER_ANDROID,
                    client_buf,
                    attrs.as_ptr(),
                );
                if img == EGL_NO_IMAGE {
                    log::warn!("MvpGl: eglCreateImageKHR(AHB) failed err=0x{:x}", eglGetError());
                    return false;
                }
                if !self.ahb_logged {
                    log::info!("MvpGl: AHardwareBuffer zero-copy display active (EGLImage cached)");
                    self.ahb_logged = true;
                }
                self.ahb_images.insert(key, img);
                img
            };
            glBindTexture(GL_TEXTURE_2D, self.dmabuf_tex);
            target_tex(GL_TEXTURE_2D, image);
            self.draw_textured_quad(vw, vh, self.dmabuf_tex, swap_rb)
        }
    }

    pub fn draw_dmabuf(&mut self, vw: i32, vh: i32, dmabuf: &Dmabuf) -> bool {
        if !self.dmabuf_import {
            return false;
        }
        let (Some(create_image), Some(destroy_image), Some(target_tex)) =
            (self.create_image, self.destroy_image, self.target_tex)
        else {
            return false;
        };
        let fmt = dmabuf.format();
        let size = dmabuf.size();
        let swap_rb = matches!(fmt.code, Fourcc::Argb8888 | Fourcc::Xrgb8888);
        let modifier: u64 = fmt.modifier.into();
        let has_mod = self.dmabuf_modifiers && modifier != u64::MAX;

        let mut attrs: Vec<isize> = vec![
            EGL_WIDTH as isize,
            size.w as isize,
            EGL_HEIGHT as isize,
            size.h as isize,
            EGL_LINUX_DRM_FOURCC_EXT,
            fmt.code as u32 as isize,
        ];
        let plane_keys = [
            (
                EGL_DMA_BUF_PLANE0_FD_EXT,
                EGL_DMA_BUF_PLANE0_OFFSET_EXT,
                EGL_DMA_BUF_PLANE0_PITCH_EXT,
                EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT,
                EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT,
            ),
            (
                EGL_DMA_BUF_PLANE1_FD_EXT,
                EGL_DMA_BUF_PLANE1_OFFSET_EXT,
                EGL_DMA_BUF_PLANE1_PITCH_EXT,
                EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT,
                EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT,
            ),
            (
                EGL_DMA_BUF_PLANE2_FD_EXT,
                EGL_DMA_BUF_PLANE2_OFFSET_EXT,
                EGL_DMA_BUF_PLANE2_PITCH_EXT,
                EGL_DMA_BUF_PLANE2_MODIFIER_LO_EXT,
                EGL_DMA_BUF_PLANE2_MODIFIER_HI_EXT,
            ),
        ];
        for (i, ((handle, offset), stride)) in dmabuf
            .handles()
            .zip(dmabuf.offsets())
            .zip(dmabuf.strides())
            .take(3)
            .enumerate()
        {
            let (fd_k, off_k, pitch_k, mod_lo_k, mod_hi_k) = plane_keys[i];
            attrs.extend_from_slice(&[
                fd_k,
                handle.as_raw_fd() as c_int as isize,
                off_k,
                offset as isize,
                pitch_k,
                stride as isize,
            ]);
            if has_mod {
                attrs.extend_from_slice(&[
                    mod_lo_k,
                    (modifier & 0xffff_ffff) as isize,
                    mod_hi_k,
                    (modifier >> 32) as isize,
                ]);
            }
        }
        attrs.push(EGL_NONE as isize);

        unsafe {
            if eglMakeCurrent(self.display, self.surface, self.surface, self.context) != EGL_TRUE {
                return false;
            }
            let image = create_image(
                self.display,
                EGL_NO_CONTEXT,
                EGL_LINUX_DMA_BUF_EXT,
                ptr::null_mut(),
                attrs.as_ptr(),
            );
            if image == EGL_NO_IMAGE {
                log::warn!(
                    "MvpGl: eglCreateImageKHR(dmabuf) failed fmt={:?} {}x{} mod=0x{:x} err=0x{:x}",
                    fmt.code,
                    size.w,
                    size.h,
                    modifier,
                    eglGetError()
                );
                return false;
            }
            if !self.dmabuf_logged {
                log::info!(
                    "MvpGl: dmabuf zero-copy active fmt={:?} {}x{} planes={} mod=0x{:x}",
                    fmt.code,
                    size.w,
                    size.h,
                    dmabuf.num_planes(),
                    modifier
                );
                self.dmabuf_logged = true;
            }
            glBindTexture(GL_TEXTURE_2D, self.dmabuf_tex);
            target_tex(GL_TEXTURE_2D, image);
            if self.dmabuf_image != EGL_NO_IMAGE {
                destroy_image(self.display, self.dmabuf_image);
            }
            self.dmabuf_image = image;
            self.draw_textured_quad(vw, vh, self.dmabuf_tex, swap_rb)
        }
    }

    unsafe fn draw_textured_quad(&self, vw: i32, vh: i32, tex: GLuint, swap_rb: bool) -> bool {
        glViewport(0, 0, vw.max(1), vh.max(1));
        glUseProgram(self.program);
        glUniform1i(self.swap_loc, if swap_rb { 1 } else { 0 });
        glActiveTexture(GL_TEXTURE0);
        glBindTexture(GL_TEXTURE_2D, tex);
        glEnableVertexAttribArray(self.pos_loc);
        glVertexAttribPointer(
            self.pos_loc,
            2,
            GL_FLOAT,
            0,
            2 * std::mem::size_of::<f32>() as GLsizei,
            QUAD.as_ptr().cast(),
        );
        glDrawArrays(GL_TRIANGLES, 0, 6);
        eglSwapBuffers(self.display, self.surface) == EGL_TRUE
    }
}
