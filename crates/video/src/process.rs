//! Child-process helpers: no console windows on Windows, kill-on-drop, and
//! whole-tree termination (the PyInstaller yt-dlp executable runs a second
//! child process, and yt-dlp itself spawns ffmpeg).

use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, Command};

use crate::error::{Result, VideoError};
use crate::tools::Tool;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Process-wide Android runtime (one per app process). Set once by the mobile shell before
/// any video job starts; read by [`command`] so every yt-dlp call runs through the bundled
/// Python interpreter with `PYTHONHOME`, `LD_LIBRARY_PATH` and `SSL_CERT_FILE` set.
static EMBEDDED: std::sync::RwLock<Option<crate::EmbeddedRuntime>> = std::sync::RwLock::new(None);

pub(crate) fn set_embedded_runtime(rt: Option<crate::EmbeddedRuntime>) {
    if let Ok(mut g) = EMBEDDED.write() {
        *g = rt;
    }
}

/// The embedded runtime, if the shell configured one.
pub(crate) fn embedded_runtime() -> Option<crate::EmbeddedRuntime> {
    EMBEDDED.read().ok().and_then(|g| g.clone())
}

/// The yt-dlp file yt-dlp calls should actually run: an update downloaded from inside the
/// app takes precedence over the copy bundled in the APK (the same rule `options()` applies).
pub(crate) fn effective_ytdlp(rt: &crate::EmbeddedRuntime) -> std::path::PathBuf {
    rt.updated_ytdlp
        .clone()
        .filter(|p| p.is_file())
        .unwrap_or_else(|| rt.ytdlp.clone())
}

/// A command preconfigured for a background tool: no console window, UTF-8
/// Python I/O, null stdin, piped stdout/stderr, killed when dropped.
///
/// On Android, yt-dlp is a Python zipimport script shipped in `nativeLibraryDir`: it cannot
/// be exec'd directly, so the command runs the bundled Python launcher with `program` as its
/// first argument and the extracted stdlib/support libraries in its environment.
pub(crate) fn command(program: &Path) -> Command {
    #[cfg(target_os = "android")]
    if let Some(rt) = embedded_runtime()
        && program == effective_ytdlp(&rt)
    {
        let mut cmd = Command::new(&rt.runner);
        cmd.arg(program)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env("PYTHONHOME", &rt.python_home)
            .env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("LD_LIBRARY_PATH", rt.python_home.join("lib"))
            .env("SSL_CERT_FILE", rt.python_home.join("etc/tls/cert.pem"))
            .env("HOME", rt.python_home.parent().unwrap_or(&rt.python_home))
            .env("TMPDIR", &rt.tmp_dir)
            .env("PATH", rt.runner.parent().unwrap_or(&rt.runner))
            .env("TERM", "dumb");
        // Own process group, like every tool: the whole tree can be signalled on cancel.
        cmd.process_group(0);
        return cmd;
    }
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    // Started from the AppImage: the system's ffmpeg, yt-dlp and deno with the system's
    // libraries, not the AppImage's (#343).
    rism_engine::util::use_system_env_async(&mut cmd);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        // Own process group so the whole tree can be signalled.
        cmd.process_group(0);
    }
    cmd
}

/// A spawned child plus whatever is needed to kill its whole process tree.
pub(crate) struct Spawned {
    pub child: Child,
    #[cfg(windows)]
    job: Option<job::Job>,
}

impl Spawned {
    pub fn spawn(cmd: &mut Command) -> std::io::Result<Spawned> {
        let child = cmd.spawn()?;
        #[cfg(windows)]
        {
            let job = job::Job::new().filter(|j| child.raw_handle().is_some_and(|h| j.assign(h)));
            Ok(Spawned { child, job })
        }
        #[cfg(not(windows))]
        {
            Ok(Spawned { child })
        }
    }

    /// Kill the child and all of its descendants.
    pub async fn kill_tree(&mut self) {
        #[cfg(windows)]
        {
            if let Some(job) = &self.job {
                job.terminate();
            } else if let Some(pid) = self.child.id() {
                let _ = command(Path::new("taskkill"))
                    .args(["/T", "/F", "/PID", &pid.to_string()])
                    .status()
                    .await;
            }
        }
        #[cfg(unix)]
        {
            if let Some(pid) = self.child.id() {
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &format!("-{pid}")])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .await;
            }
        }
        let _ = self.child.kill().await;
    }
}

impl Drop for Spawned {
    /// Windows: dropping the job handle kills the tree (KILL_ON_JOB_CLOSE).
    /// Unix: `kill_on_drop` only reaches the direct child, so signal the whole group.
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Ok(None) = self.child.try_wait()
            && let Some(pid) = self.child.id()
        {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", "--", &format!("-{pid}")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// Run a short-lived command and capture its output, with a timeout.
pub(crate) async fn run_capture<I, S>(
    tool: Tool,
    program: &Path,
    args: I,
    timeout: Duration,
) -> Result<std::process::Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = command(program);
    cmd.args(args);
    let mut sp = Spawned::spawn(&mut cmd)?;
    let stdout = sp.child.stdout.take();
    let stderr = sp.child.stderr.take();
    let read_out = async move {
        let mut buf = Vec::new();
        if let Some(mut s) = stdout {
            use tokio::io::AsyncReadExt;
            let _ = s.read_to_end(&mut buf).await;
        }
        buf
    };
    let read_err = async move {
        let mut buf = Vec::new();
        if let Some(mut s) = stderr {
            use tokio::io::AsyncReadExt;
            let _ = s.read_to_end(&mut buf).await;
        }
        buf
    };
    let fut = async {
        let (out, err) = tokio::join!(read_out, read_err);
        let status = sp.child.wait().await?;
        Ok::<_, std::io::Error>(std::process::Output {
            status,
            stdout: out,
            stderr: err,
        })
    };
    match tokio::time::timeout(timeout, fut).await {
        Ok(r) => Ok(r?),
        Err(_) => {
            sp.kill_tree().await;
            Err(VideoError::ToolFailed {
                tool,
                code: None,
                message: format!("timed out after {}s", timeout.as_secs()),
            })
        }
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::RawHandle;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };

    /// Job object with KILL_ON_JOB_CLOSE: closing the handle (drop) or
    /// terminating it kills every process in the tree.
    pub struct Job(HANDLE);

    // SAFETY: a job handle is a kernel object handle usable from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new() -> Option<Job> {
            // SAFETY: plain Win32 calls with valid arguments; the handle is owned by `Job`.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(Job(h))
            }
        }

        pub fn assign(&self, process: RawHandle) -> bool {
            // SAFETY: `process` is a live process handle owned by the tokio Child.
            unsafe { AssignProcessToJobObject(self.0, process as HANDLE) != 0 }
        }

        pub fn terminate(&self) {
            // SAFETY: valid job handle.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: we own the handle.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
