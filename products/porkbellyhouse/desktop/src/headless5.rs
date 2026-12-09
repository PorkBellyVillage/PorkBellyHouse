//! A live lock identifies this workbench's independent host across UI restarts.
//! Commands never address a PID (which could already belong to another process).
#[cfg(windows)]
mod platform {
    use std::{ffi::c_void, io, ptr};
    type Handle = *mut c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(sa: *const c_void, owner: i32, name: *const u16) -> Handle;
        fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle;
        fn CreateEventW(sa: *const c_void, manual: i32, initial: i32, name: *const u16) -> Handle;
        fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
        fn SetEvent(event: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, timeout: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetLastError() -> u32;
    }
    const LOCK: &str = "Local\\PorkBellyHouse.Headless.Session.v1";
    const STOP: &str = "Local\\PorkBellyHouse.Headless.Stop.v1";
    fn name(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    struct Owned(Handle);
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    impl Owned {
        fn wrap(h: Handle) -> io::Result<Self> {
            if h.is_null() {
                Err(io::Error::last_os_error())
            } else {
                Ok(Self(h))
            }
        }
    }
    pub fn active() -> bool {
        unsafe { Owned::wrap(OpenMutexW(0x00100000, 0, name(LOCK).as_ptr())).is_ok() }
    }
    pub fn stop() -> io::Result<()> {
        let handle = unsafe { Owned::wrap(OpenEventW(0x2, 0, name(STOP).as_ptr())) }?;
        if unsafe { SetEvent(handle.0) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    pub struct Owner {
        _lock: Owned,
        stop: Owned,
    }
    impl Owner {
        pub fn acquire() -> io::Result<Self> {
            let label = name(LOCK);
            let lock = unsafe { CreateMutexW(ptr::null(), 0, label.as_ptr()) };
            let existed = unsafe { GetLastError() } == 183;
            let lock = Owned::wrap(lock)?;
            if existed {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Headless session already running",
                ));
            }
            let stop =
                unsafe { Owned::wrap(CreateEventW(ptr::null(), 1, 0, name(STOP).as_ptr())) }?;
            Ok(Self { _lock: lock, stop })
        }
        pub fn stopping(&self) -> bool {
            unsafe { WaitForSingleObject(self.stop.0, 0) == 0 }
        }
    }
}
#[cfg(unix)]
mod platform {
    use std::{
        env,
        fs::{self, File, OpenOptions},
        io,
        os::unix::{
            fs::{DirBuilderExt, OpenOptionsExt},
            io::AsRawFd,
            net::UnixDatagram,
        },
        path::PathBuf,
    };
    extern "C" {
        fn flock(fd: i32, op: i32) -> i32;
    }
    fn dir() -> io::Result<PathBuf> {
        let base = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/share")))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No user runtime directory"))?;
        Ok(base.join("PorkBellyHouse"))
    }
    pub fn active() -> bool {
        let Ok(file) = dir().and_then(|p| File::open(p.join("headless.lock"))) else {
            return false;
        };
        (unsafe { flock(file.as_raw_fd(), 2 | 4) }) != 0
            && io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock
    }
    pub fn stop() -> io::Result<()> {
        UnixDatagram::unbound()?
            .send_to(b"stop", dir()?.join("headless.sock"))
            .map(|_| ())
    }
    pub struct Owner {
        _lock: File,
        control: UnixDatagram,
        socket: PathBuf,
    }
    impl Owner {
        pub fn acquire() -> io::Result<Self> {
            let dir = dir()?;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)?;
            let lock = OpenOptions::new()
                .create(true)
                .truncate(false)
                .mode(0o600)
                .read(true)
                .write(true)
                .open(dir.join("headless.lock"))?;
            if unsafe { flock(lock.as_raw_fd(), 2 | 4) } != 0 {
                return Err(io::Error::last_os_error());
            }
            let socket = dir.join("headless.sock");
            match fs::remove_file(&socket) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            let control = UnixDatagram::bind(&socket)?;
            control.set_nonblocking(true)?;
            Ok(Self {
                _lock: lock,
                control,
                socket,
            })
        }
        pub fn stopping(&self) -> bool {
            let mut data = [0; 4];
            self.control.recv(&mut data).ok() == Some(4) && &data == b"stop"
        }
    }
    impl Drop for Owner {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.socket);
        }
    }
}
#[allow(unused_imports)]
pub use platform::{active, stop, Owner};
