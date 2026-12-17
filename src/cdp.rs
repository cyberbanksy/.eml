//! Minimal Chrome DevTools Protocol client.
//!
//! Chrome is driven over a private pipe (`--remote-debugging-pipe`), so no local
//! TCP port is open while an email renders. On Unix the pipe is descriptors 3
//! and 4. On Windows it is two inherited handles named with
//! `--remote-debugging-io-pipes`, which Chrome and Edge accept from version 117.
//!
//! Two cases on Windows cannot use the pipe and use the DevTools WebSocket on
//! 127.0.0.1 instead, with a warning on stderr: a browser older than 117, which
//! closes the pipe at once, and a doteml holding the elevated half of an
//! administrator token, where Chrome relaunches itself without it and the new
//! process inherits nothing. That port has no authentication: any account on the
//! machine can connect to it for as long as the browser runs.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::error::{Error, Result};

/// Event handler for one session. Returns notifications to send back (method, params).
pub type Handler = Box<dyn FnMut(&Value) -> Vec<(String, Value)>>;

#[cfg(any(unix, windows))]
use crate::ws::MAX_MESSAGE_BYTES;

pub struct Browser {
    child: Child,
    log: File,
    profile: PathBuf,
    transport: Option<Transport>,
    next_id: u64,
    handlers: HashMap<String, Handler>,
    timeout: Duration,
    closed: bool,
}

fn cdp_err(msg: impl Into<String>) -> Error {
    Error::Cdp(msg.into())
}

fn closed() -> Error {
    cdp_err("DevTools connection closed")
}

/// Wait for Chrome to publish its DevTools port. Retries on any read error: Windows
/// locks `DevToolsActivePort` while Chrome is still writing it.
pub fn wait_for_port(
    mut read: impl FnMut() -> io::Result<String>,
    mut alive: impl FnMut() -> bool,
    log_tail: impl FnOnce() -> String,
    timeout: Duration,
) -> Result<(u16, String)> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !alive() {
            return Err(cdp_err(format!(
                "Browser exited on startup:\n{}",
                log_tail()
            )));
        }
        if let Ok(text) = read() {
            let mut lines = text.split_whitespace();
            if let (Some(port), Some(path)) = (lines.next(), lines.next())
                && let Ok(port) = port.parse()
            {
                return Ok((port, path.to_string()));
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(cdp_err("Timed out waiting for the browser to start"))
}

/// How long a cleanly exited launcher's browser gets to publish its DevTools port.
pub const HANDOFF_GRACE: Duration = Duration::from_secs(10);

/// Is the browser still starting? `exited` is the launched process: `None` while it runs,
/// `Some(success)` once it exits. Chrome started from an elevated process relaunches
/// itself to drop privileges and the launcher exits 0, so a clean exit gets
/// `HANDOFF_GRACE` for the relaunched browser to write the port file.
pub fn still_starting(exited: Option<bool>, handoff: &mut Option<Instant>) -> bool {
    match exited {
        None => true,
        Some(true) => handoff.get_or_insert_with(Instant::now).elapsed() < HANDOFF_GRACE,
        Some(false) => false,
    }
}

// --- transports ---

enum Transport {
    #[cfg(any(unix, windows))]
    Pipe(pipe::Pipe),
    #[cfg(not(unix))]
    Ws(crate::ws::Ws),
}

impl Transport {
    fn send(&mut self, text: &str) -> Result<()> {
        match self {
            #[cfg(any(unix, windows))]
            Transport::Pipe(p) => p.send(text),
            #[cfg(not(unix))]
            Transport::Ws(w) => w.send(text),
        }
    }

    /// Next message, or `None` if nothing arrived within `timeout`.
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>> {
        match self {
            #[cfg(any(unix, windows))]
            Transport::Pipe(p) => p.recv(timeout),
            #[cfg(not(unix))]
            Transport::Ws(w) => w.recv(timeout),
        }
    }

    fn close(self) {
        match self {
            #[cfg(any(unix, windows))]
            Transport::Pipe(p) => p.close(),
            #[cfg(not(unix))]
            Transport::Ws(w) => w.close(),
        }
    }
}

#[cfg(unix)]
mod pipe {
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::process::Command;
    use std::time::Duration;

    use super::{MAX_MESSAGE_BYTES, cdp_err, closed};
    use crate::error::Result;

    /// Chrome reads JSON messages from fd 3 and writes them to fd 4, each `\0`-terminated.
    pub struct Pipe {
        reader: File,
        writer: Option<File>,
        buf: Vec<u8>,
        /// The child's ends, held open until spawn so pre_exec can dup2 them.
        child_ends: Option<(OwnedFd, OwnedFd)>,
    }

    fn pair() -> std::io::Result<(OwnedFd, OwnedFd)> {
        let mut fds = [0; 2];
        // SAFETY: `fds` is a valid out-pointer for two descriptors.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the descriptors were just created and are owned by nobody else.
        let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        for fd in [&r, &w] {
            // Don't leak the parent's ends into the child; pre_exec dup2s the right ones.
            if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok((r, w))
    }

    /// Set up `cmd` to talk over fds 3/4 and return the parent's ends.
    pub fn attach(cmd: &mut Command) -> std::io::Result<Pipe> {
        use std::os::unix::process::CommandExt;
        let (chrome_reads, we_write) = pair()?;
        let (we_read, chrome_writes) = pair()?;
        let (in_fd, out_fd) = (chrome_reads.as_raw_fd(), chrome_writes.as_raw_fd());
        cmd.arg("--remote-debugging-pipe");
        // SAFETY: only async-signal-safe calls (fcntl, dup2, close) run between fork and exec.
        unsafe {
            cmd.pre_exec(move || {
                // The pipe ends may themselves be fds 3/4 (dup2 onto itself keeps CLOEXEC
                // and the fd would vanish at exec), so park copies high up first.
                let a = libc::fcntl(in_fd, libc::F_DUPFD, 10);
                let b = libc::fcntl(out_fd, libc::F_DUPFD, 10);
                if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::close(a);
                libc::close(b);
                Ok(())
            });
        }
        Ok(Pipe {
            reader: File::from(we_read),
            writer: Some(File::from(we_write)),
            buf: Vec::new(),
            child_ends: Some((chrome_reads, chrome_writes)),
        })
    }

    impl Pipe {
        /// Drop the child's ends after spawn, so EOF reaches us when Chrome exits.
        pub fn release_child_ends(&mut self) {
            self.child_ends.take();
        }

        pub fn send(&mut self, text: &str) -> Result<()> {
            use std::io::Write;
            let w = self.writer.as_mut().ok_or_else(closed)?;
            w.write_all(text.as_bytes())
                .and_then(|()| w.write_all(b"\0"))
                .map_err(|_| closed())
        }

        pub fn recv(&mut self, timeout: Duration) -> Result<Option<String>> {
            let deadline = std::time::Instant::now() + timeout;
            loop {
                if let Some(pos) = self.buf.iter().position(|&b| b == 0) {
                    let msg: Vec<u8> = self.buf.drain(..=pos).collect();
                    return Ok(Some(
                        String::from_utf8_lossy(&msg[..msg.len() - 1]).into_owned(),
                    ));
                }
                if self.buf.len() > MAX_MESSAGE_BYTES {
                    return Err(cdp_err("DevTools message too large"));
                }
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    return Ok(None);
                }
                let mut pfd = libc::pollfd {
                    fd: self.reader.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: `pfd` is a valid pollfd for the duration of the call.
                let ready = unsafe {
                    libc::poll(&mut pfd, 1, left.as_millis().min(i32::MAX as u128) as i32)
                };
                if ready == 0 {
                    return Ok(None);
                }
                if ready < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(err.into());
                }
                let mut chunk = [0u8; 65536];
                match self.reader.read(&mut chunk) {
                    Ok(0) => return Err(closed()),
                    Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => return Err(closed()),
                }
            }
        }

        pub fn close(mut self) {
            self.writer.take(); // EOF on fd 3 tells Chrome to shut down
        }
    }
}

#[cfg(windows)]
mod pipe {
    use std::ffi::c_void;
    use std::io::{PipeReader, PipeWriter, Read, Write};
    use std::os::windows::io::AsRawHandle;
    use std::process::Command;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::Duration;

    use super::{MAX_MESSAGE_BYTES, cdp_err, closed};
    use crate::error::Result;

    const HANDLE_FLAG_INHERIT: u32 = 1;
    const TOKEN_QUERY: u32 = 0x0008;
    /// `TokenElevationType` in `TOKEN_INFORMATION_CLASS`.
    const TOKEN_ELEVATION_TYPE: u32 = 18;
    /// `TokenElevationTypeFull`: the elevated half of a split administrator token.
    const TOKEN_ELEVATION_TYPE_FULL: u32 = 2;
    /// Chunks the read thread may hold before it waits for the main thread.
    const QUEUED_CHUNKS: usize = 64;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(
            token: *mut c_void,
            class: u32,
            info: *mut c_void,
            len: u32,
            returned: *mut u32,
        ) -> i32;
    }

    /// Whether this process was started with "Run as administrator" while UAC is
    /// on. Chrome then relaunches itself without the extra rights, and the new
    /// process inherits no handles, so the pipe cannot reach it.
    pub fn elevated() -> bool {
        let mut token = std::ptr::null_mut();
        let mut kind: u32 = 0;
        let mut returned: u32 = 0;
        // SAFETY: every pointer is to a live local of the right size, the
        // pseudo-handle from GetCurrentProcess needs no closing, and the token
        // handle is closed before returning.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let ok = GetTokenInformation(
                token,
                TOKEN_ELEVATION_TYPE,
                (&raw mut kind).cast(),
                size_of::<u32>() as u32,
                &mut returned,
            );
            CloseHandle(token);
            ok != 0 && kind == TOKEN_ELEVATION_TYPE_FULL
        }
    }

    /// Chrome reads JSON messages from one inherited handle and writes them to
    /// another, each `\0`-terminated, exactly as on fds 3 and 4 elsewhere.
    pub struct Pipe {
        /// Chunks from a thread that blocks on the pipe: an anonymous pipe has no
        /// read timeout of its own.
        incoming: Receiver<Vec<u8>>,
        writer: Option<PipeWriter>,
        buf: Vec<u8>,
        /// The browser's ends, held open (and inheritable) until spawn.
        child_ends: Option<(PipeReader, PipeWriter)>,
    }

    /// Mark `handle` to be inherited by the next child process and return its
    /// value. An inherited handle has the same value in the child.
    fn inheritable(handle: &impl AsRawHandle) -> std::io::Result<usize> {
        let raw = handle.as_raw_handle();
        // SAFETY: `raw` is a live handle owned by `handle` for the whole call.
        let ok = unsafe { SetHandleInformation(raw, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(raw as usize)
    }

    /// Set up `cmd` to talk over two anonymous pipes and return the parent's ends.
    /// Only the browser's two ends are inheritable; ours never reach it.
    pub fn attach(cmd: &mut Command) -> std::io::Result<Pipe> {
        let (chrome_reads, we_write) = std::io::pipe()?;
        let (mut we_read, chrome_writes) = std::io::pipe()?;
        let input = inheritable(&chrome_reads)?;
        let output = inheritable(&chrome_writes)?;
        cmd.arg("--remote-debugging-pipe")
            .arg(format!("--remote-debugging-io-pipes={input},{output}"));
        // Bounded: a browser that writes faster than doteml reads waits in its
        // own write, not in doteml's memory.
        let (tx, incoming) = std::sync::mpsc::sync_channel(QUEUED_CHUNKS);
        std::thread::spawn(move || {
            let mut chunk = vec![0u8; 65536];
            // Ends when every write end is closed (the browser exited) or when
            // nobody is listening any more.
            while let Ok(n) = we_read.read(&mut chunk) {
                if n == 0 || tx.send(chunk[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(Pipe {
            incoming,
            writer: Some(we_write),
            buf: Vec::new(),
            child_ends: Some((chrome_reads, chrome_writes)),
        })
    }

    impl Pipe {
        /// Drop the browser's ends after spawn, so the read thread sees the end
        /// of the pipe when the browser exits.
        pub fn release_child_ends(&mut self) {
            self.child_ends.take();
        }

        pub fn send(&mut self, text: &str) -> Result<()> {
            let w = self.writer.as_mut().ok_or_else(closed)?;
            w.write_all(text.as_bytes())
                .and_then(|()| w.write_all(b"\0"))
                .map_err(|_| closed())
        }

        pub fn recv(&mut self, timeout: Duration) -> Result<Option<String>> {
            let deadline = std::time::Instant::now() + timeout;
            loop {
                if let Some(pos) = self.buf.iter().position(|&b| b == 0) {
                    let msg: Vec<u8> = self.buf.drain(..=pos).collect();
                    return Ok(Some(
                        String::from_utf8_lossy(&msg[..msg.len() - 1]).into_owned(),
                    ));
                }
                if self.buf.len() > MAX_MESSAGE_BYTES {
                    return Err(cdp_err("DevTools message too large"));
                }
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    return Ok(None);
                }
                match self.incoming.recv_timeout(left) {
                    Ok(chunk) => self.buf.extend_from_slice(&chunk),
                    Err(RecvTimeoutError::Timeout) => return Ok(None),
                    Err(RecvTimeoutError::Disconnected) => return Err(closed()),
                }
            }
        }

        pub fn close(mut self) {
            self.writer.take(); // the end of its input tells Chrome to shut down
        }
    }
}

/// Stage tracing for diagnosing a browser start (`DOTEML_DEBUG=1`).
#[cfg(windows)]
fn trace(stage: &str) {
    if std::env::var_os("DOTEML_DEBUG").is_some() {
        eprintln!("[chrome] {stage}");
    }
}

/// Said once per run, every time the port is used: it is the weaker channel.
#[cfg(windows)]
fn warn_port_in_use() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        eprintln!(
            "Warning: the browser is being driven over a port on 127.0.0.1, which other \
             accounts on this PC can reach while doteml runs. The private pipe needs Chrome \
             or Edge 117 or newer, and a prompt that was not started with \"Run as administrator\"."
        );
    });
}

/// `DOTEML_CHROME_NO_SANDBOX=1` (also `true` or `yes`). Anything else, including
/// unset, leaves the sandbox on. The container image sets it; a normal install does not.
fn chrome_no_sandbox_requested() -> bool {
    matches!(
        std::env::var("DOTEML_CHROME_NO_SANDBOX").ok().as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

impl Browser {
    /// Start the browser and connect to it over a private pipe.
    ///
    /// On Windows two cases use a loopback port instead, with a warning: an
    /// elevated doteml (Chrome would relaunch itself and lose the pipe, so the
    /// pipe is not tried), and a browser that closes the pipe, as one older than
    /// 117 does. A browser that is merely slow is an error, not a reason to use
    /// the port.
    pub fn launch(executable: &Path, timeout: Duration) -> Result<Browser> {
        #[cfg(windows)]
        {
            if pipe::elevated() {
                trace("elevated: the browser would relaunch itself and lose the pipe");
            } else {
                match Self::start(executable, timeout, true) {
                    Ok(browser) => return Ok(browser),
                    Err(Error::Cdp(msg)) if msg.starts_with("Timed out") => {
                        return Err(Error::Cdp(msg));
                    }
                    Err(e) => trace(&format!("the browser closed the private pipe ({e})")),
                }
            }
            warn_port_in_use();
            Self::start(executable, timeout, false)
        }
        #[cfg(not(windows))]
        Self::start(executable, timeout, cfg!(unix))
    }

    /// `"pipe"` or `"port"`: how this browser is being driven.
    pub fn transport_name(&self) -> &'static str {
        match self.transport {
            #[cfg(any(unix, windows))]
            Some(Transport::Pipe(_)) => "pipe",
            #[cfg(not(unix))]
            Some(Transport::Ws(_)) => "port",
            None => "closed",
        }
    }

    fn start(executable: &Path, timeout: Duration, use_pipe: bool) -> Result<Browser> {
        let profile = crate::fsutil::private_tempdir("doteml-")?.keep();
        // A file, not a pipe: Chrome logs a lot and would block once a pipe buffer fills.
        let log = tempfile::tempfile()?;
        let mut cmd = Command::new(executable);
        cmd.args([
            "--headless=new",
            &format!("--user-data-dir={}", profile.display()),
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
            // Link targets in the email are not resolved ahead of a click.
            "--dns-prefetch-disable",
            "--disable-component-update",
            "--disable-sync",
            "--disable-default-apps",
            "--mute-audio",
            "--hide-scrollbars",
            // Background targets otherwise stop producing frames under load (screenshots fail).
            "--disable-renderer-backgrounding",
            "--disable-background-timer-throttling",
            "--disable-backgrounding-occluded-windows",
        ]);
        // Root cannot use the setuid sandbox. Containers set DOTEML_CHROME_NO_SANDBOX
        // because Docker's default seccomp profile blocks the user namespaces the
        // sandbox needs, and /dev/shm there is too small. Scripts stay off either way.
        #[cfg(unix)]
        let sandbox_off = chrome_no_sandbox_requested() || unsafe { libc::geteuid() } == 0;
        #[cfg(not(unix))]
        let sandbox_off = chrome_no_sandbox_requested();
        if sandbox_off {
            cmd.arg("--no-sandbox");
        }
        if chrome_no_sandbox_requested() {
            cmd.arg("--disable-dev-shm-usage");
        }
        #[cfg(any(unix, windows))]
        let mut pipe_transport = if use_pipe {
            Some(pipe::attach(&mut cmd)?)
        } else {
            None
        };
        if !use_pipe {
            cmd.arg("--remote-debugging-port=0");
        }
        cmd.arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log.try_clone()?));
        let child = cmd.spawn()?;
        #[cfg(any(unix, windows))]
        if let Some(pipe) = pipe_transport.as_mut() {
            pipe.release_child_ends();
        }

        let mut browser = Browser {
            child,
            log,
            profile,
            transport: None,
            next_id: 0,
            handlers: HashMap::new(),
            timeout,
            closed: false,
        };
        #[cfg(any(unix, windows))]
        {
            browser.transport = pipe_transport.map(Transport::Pipe);
        }
        match browser.connect() {
            Ok(()) => Ok(browser),
            Err(e) => {
                browser.shutdown();
                Err(e)
            }
        }
    }

    fn log_tail(&mut self) -> String {
        let mut text = String::new();
        let _ = self.log.seek(SeekFrom::Start(0));
        let _ = self.log.read_to_string(&mut text);
        let text = text.trim();
        text.chars()
            .rev()
            .take(800)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    #[cfg(unix)]
    fn connect(&mut self) -> Result<()> {
        // The pipe is live from the start; a failed launch shows up as EOF on the first read.
        if self.child_exited() {
            return Err(cdp_err(format!(
                "Browser exited on startup:\n{}",
                self.log_tail()
            )));
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn connect(&mut self) -> Result<()> {
        if self.transport.is_some() {
            // The pipe proves itself with one answer. A browser that cannot use
            // it closes its end or exits, and the caller starts again on a port.
            return self.send("Browser.getVersion", json!({}), None).map(|_| ());
        }
        let marker = self.profile.join("DevToolsActivePort");
        let child = &mut self.child;
        let log = &mut self.log;
        let mut handoff = None;
        let (port, path) = wait_for_port(
            || std::fs::read_to_string(&marker),
            || {
                let exited = match child.try_wait() {
                    Ok(None) => None,
                    Ok(Some(status)) => Some(status.success()),
                    Err(_) => Some(false),
                };
                still_starting(exited, &mut handoff)
            },
            || {
                let mut text = String::new();
                let _ = log.seek(SeekFrom::Start(0));
                let _ = log.read_to_string(&mut text);
                let text = text.trim();
                text.chars()
                    .rev()
                    .take(800)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect()
            },
            self.timeout,
        )?;
        self.transport = Some(Transport::Ws(crate::ws::connect(
            port,
            &path,
            self.timeout,
        )?));
        Ok(())
    }

    fn transport(&mut self) -> Result<&mut Transport> {
        self.transport.as_mut().ok_or_else(closed)
    }

    fn write(&mut self, message: Value) -> Result<()> {
        self.transport()?.send(&message.to_string())
    }

    /// Next JSON message, or `None` if nothing arrived within `timeout`.
    fn read(&mut self, timeout: Duration) -> Result<Option<Value>> {
        let text = match self.transport()?.recv(timeout) {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(None),
            Err(e) => {
                if self.child_exited() {
                    return Err(cdp_err(format!("Browser exited:\n{}", self.log_tail())));
                }
                return Err(e);
            }
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| cdp_err(format!("Bad DevTools message: {e}")))
    }

    fn child_exited(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(None) => false,
            // On Windows a clean exit can be the launcher handing off to a relaunched
            // browser (see `still_starting`); a dead browser then shows as a closed socket.
            Ok(Some(status)) => !(cfg!(windows) && status.success()),
            Err(_) => true,
        }
    }

    pub fn send(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        self.send_within(method, params, session, self.timeout)
    }

    /// [`Browser::send`], waiting up to `timeout` for the reply.
    pub fn send_within(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            message["sessionId"] = json!(s);
        }
        self.write(message)?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(cdp_err(format!("Timed out waiting for {method}")));
            }
            let Some(reply) = self.read(left.min(Duration::from_millis(250)))? else {
                if self.child_exited() {
                    return Err(cdp_err(format!("Browser exited:\n{}", self.log_tail())));
                }
                continue;
            };
            if reply.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = reply.get("error") {
                    let msg = err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("error");
                    return Err(cdp_err(format!("{method}: {msg}")));
                }
                return Ok(reply.get("result").cloned().unwrap_or(json!({})));
            }
            self.dispatch(&reply)?;
        }
    }

    /// Send without waiting for the reply.
    pub fn notify(&mut self, method: &str, params: Value, session: &str) -> Result<()> {
        self.next_id += 1;
        let message =
            json!({"id": self.next_id, "method": method, "params": params, "sessionId": session});
        self.write(message)
    }

    /// Dispatch events until `done()` is true. `Ok(false)` on timeout.
    pub fn pump_until(
        &mut self,
        mut done: impl FnMut() -> bool,
        timeout: Duration,
    ) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        while !done() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            if let Some(message) = self.read(left.min(Duration::from_millis(250)))? {
                self.dispatch(&message)?;
            }
        }
        Ok(true)
    }

    pub fn on(&mut self, session: &str, handler: Handler) {
        self.handlers.insert(session.to_string(), handler);
    }

    pub fn off(&mut self, session: &str) {
        self.handlers.remove(session);
    }

    fn dispatch(&mut self, message: &Value) -> Result<()> {
        if message.get("method").is_none() {
            return Ok(());
        }
        let session = message
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let Some(handler) = self.handlers.get_mut(&session) else {
            return Ok(());
        };
        for (method, params) in handler(message) {
            self.notify(&method, params, &session)?;
        }
        Ok(())
    }

    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(mut t) = self.transport.take() {
            let _ = t.send(&json!({"id": 0, "method": "Browser.close"}).to_string());
            // Wait for the reply or a dropped connection: closing first can lose the
            // request, and a relaunched browser has no process handle to kill instead.
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                match t.recv(Duration::from_millis(100)) {
                    Ok(Some(text)) => {
                        let reply: Value = serde_json::from_str(&text).unwrap_or_default();
                        if reply.get("id").and_then(Value::as_u64) == Some(0) {
                            break;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
            t.close();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        // Windows may hold profile files briefly after exit, longer when a relaunched
        // browser (which we hold no handle to) is still closing after Browser.close.
        for _ in 0..50 {
            let _ = std::fs::remove_dir_all(&self.profile);
            if !self.profile.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.shutdown();
    }
}
