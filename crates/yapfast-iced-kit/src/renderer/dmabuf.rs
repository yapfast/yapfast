//! VA-API exports one BGRA DMA-BUF per slot. Acknowledge the import
//! only after EGL and wgpu both own a reference to its storage.
use glow::HasContext;
use iced_wgpu::{SharedVideo, wgpu};
use std::{
    ffi::c_void,
    io,
    mem::{size_of, size_of_val},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixDatagram},
    },
    ptr,
    sync::Arc,
};

const IMPORTED: u64 = 1 << 63;

pub struct Target {
    socket: UnixDatagram,
    frame: Option<Arc<SharedVideo>>,
    pub token: u64,
    pub size: (u32, u32),
}

impl Target {
    pub fn new(renderer: &iced::Renderer, token: u64, size: (u32, u32)) -> Option<Self> {
        let iced::Renderer::Primary(renderer) = renderer else {
            return None;
        };
        // SAFETY: only inspect the device under the HAL guard.
        unsafe { renderer.video_device().as_hal::<wgpu::hal::api::Gles>()? };
        let token = (token & !IMPORTED).max(1);
        let name = format!("yapfast-{token:016x}");
        let addr = SocketAddr::from_abstract_name(name.as_bytes()).ok()?;
        let socket = UnixDatagram::bind_addr(&addr).ok()?;
        socket.set_nonblocking(true).ok()?;
        let yes = 1_i32;
        // SAFETY: setsockopt reads one initialized integer.
        if unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PASSCRED,
                ptr::from_ref(&yes).cast(),
                size_of_val(&yes) as _,
            )
        } != 0
        {
            return None;
        }
        Some(Self {
            socket,
            frame: None,
            token,
            size,
        })
    }

    pub fn receive(&mut self, renderer: &iced::Renderer) -> Result<(), io::Error> {
        if self.frame.is_some() {
            return Ok(());
        }
        let Some((fd, meta)) = descriptor(&self.socket)? else {
            return Ok(());
        };
        let iced::Renderer::Primary(renderer) = renderer else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let texture = import(renderer.video_device(), self.size, fd, meta)
            .ok_or(io::ErrorKind::Unsupported)?;
        self.frame = Some(renderer.bind_video(&texture));
        self.token |= IMPORTED;
        Ok(())
    }

    pub fn bind(
        &self,
        renderer: &mut iced::Renderer,
        id: iced::advanced::image::Id,
        lease: Arc<dyn Send + Sync>,
    ) {
        if let (iced::Renderer::Primary(renderer), Some(frame)) = (renderer, &self.frame) {
            renderer.use_shared_video(id, frame.clone(), lease);
        }
    }
}

fn descriptor(socket: &UnixDatagram) -> io::Result<Option<(OwnedFd, [u32; 5])>> {
    let mut meta = [0u32; 5];
    let mut control = [0usize; 16];
    let mut iov = libc::iovec {
        iov_base: meta.as_mut_ptr().cast(),
        iov_len: size_of_val(&meta),
    };
    // SAFETY: the kernel fills the aligned control buffer. Walk only complete
    // messages and adopt all received fds, including on malformed messages.
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = size_of_val(&control);
        let bytes = libc::recvmsg(socket.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC);
        if bytes < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::WouldBlock {
                Ok(None)
            } else {
                Err(e)
            };
        }
        let mut header = libc::CMSG_FIRSTHDR(&msg);
        let mut local = false;
        let mut fd = None;
        let mut count = 0;
        while !header.is_null() {
            let data = libc::CMSG_DATA(header);
            let length = (*header)
                .cmsg_len
                .saturating_sub(libc::CMSG_LEN(0) as usize);
            if (*header).cmsg_level == libc::SOL_SOCKET {
                match (*header).cmsg_type {
                    libc::SCM_CREDENTIALS if length == size_of::<libc::ucred>() => {
                        local = data.cast::<libc::ucred>().read_unaligned().uid == libc::geteuid();
                    }
                    libc::SCM_RIGHTS => {
                        for i in 0..length / size_of::<i32>() {
                            fd = Some(OwnedFd::from_raw_fd(
                                data.cast::<i32>().add(i).read_unaligned(),
                            ));
                            count += 1;
                        }
                    }
                    _ => {}
                }
            }
            header = libc::CMSG_NXTHDR(&msg, header);
        }
        if !local
            || count != 1
            || bytes != iov.iov_len as isize
            || msg.msg_flags & (libc::MSG_CTRUNC | libc::MSG_TRUNC) != 0
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(fd.map(|fd| (fd, meta)))
    }
}

fn import(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    fd: OwnedFd,
    [fourcc, offset, pitch, lo, hi]: [u32; 5],
) -> Option<wgpu::Texture> {
    if fourcc != u32::from_le_bytes(*b"AR24") || pitch < width.checked_mul(4)? {
        return None;
    }
    type Handle = *mut c_void;
    type Create = unsafe extern "system" fn(Handle, Handle, u32, Handle, *const i32) -> Handle;
    type Destroy = unsafe extern "system" fn(Handle, Handle) -> u32;
    type Attach = unsafe extern "system" fn(u32, Handle);
    // SAFETY: use the renderer's locked EGL context and the extension ABI.
    // EGL retains the fd's storage and GL retains the EGL image. HAL takes
    // ownership of the GL name. Restore the previous binding before unlock.
    unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Gles>()?;
        let context = hal.context();
        let egl = context.egl_instance()?;
        let display = *context.raw_display()?;
        let extensions = egl
            .query_string(Some(display), 0x3055)
            .ok()?
            .to_str()
            .ok()?;
        if !extensions.contains("EGL_EXT_image_dma_buf_import") {
            return None;
        }
        let mut attrs = vec![
            0x3057,
            width as i32,
            0x3056,
            height as i32,
            0x3271,
            fourcc as i32,
            0x3272,
            fd.as_raw_fd(),
            0x3273,
            offset.try_into().ok()?,
            0x3274,
            pitch.try_into().ok()?,
        ];
        if (hi, lo) != (0x00ff_ffff, u32::MAX) {
            if extensions.contains("EGL_EXT_image_dma_buf_import_modifiers") {
                attrs.extend([0x3443, lo as i32, 0x3444, hi as i32]);
            } else if (hi, lo) != (0, 0) {
                return None;
            }
        }
        attrs.push(0x3038);
        let gl = context.lock();
        if !gl.supported_extensions().contains("GL_OES_EGL_image") {
            return None;
        }
        let create: Create = std::mem::transmute(egl.get_proc_address("eglCreateImageKHR")?);
        let destroy: Destroy = std::mem::transmute(egl.get_proc_address("eglDestroyImageKHR")?);
        let attach: Attach =
            std::mem::transmute(egl.get_proc_address("glEGLImageTargetTexture2DOES")?);
        let display = display.as_ptr();
        let texture = gl.create_texture().ok()?;
        let image = create(
            display,
            ptr::null_mut(),
            0x3270,
            ptr::null_mut(),
            attrs.as_ptr(),
        );
        if image.is_null() {
            gl.delete_texture(texture);
            return None;
        }
        let previous = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        attach(glow::TEXTURE_2D, image);
        gl.bind_texture(glow::TEXTURE_2D, previous);
        destroy(display, image);
        if gl.get_error() != glow::NO_ERROR {
            gl.delete_texture(texture);
            return None;
        }
        drop(gl);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let dimension = wgpu::TextureDimension::D2;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let raw = hal.texture_from_raw(
            texture.0,
            &wgpu::hal::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension,
                format,
                usage: wgpu::TextureUses::COPY_SRC,
                memory_flags: wgpu::hal::MemoryFlags::empty(),
                view_formats: vec![],
            },
            None,
        );
        drop(hal);
        Some(device.create_texture_from_hal::<wgpu::hal::api::Gles>(
            raw,
            &wgpu::TextureDescriptor {
                label: Some("VA-API DMA-BUF"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension,
                format,
                usage: wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            },
        ))
    }
}
